// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Lower the first supported builder shapes to typed async Rust.

use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use syn::{
    Error, Expr, ExprCall, ExprMethodCall, GenericArgument, ItemFn, Path, Result, ReturnType, Stmt,
    Type, TypeParamBound,
};

pub(crate) fn emit(route: &mut ItemFn, root: &Path) -> Result<()> {
    let Some(Stmt::Expr(declaration, None)) = route.block.stmts.last_mut() else {
        return Err(Error::new_spanned(
            &route.block,
            "expected a tail route builder expression",
        ));
    };
    let route_ir = read_route(declaration)?;
    let (instruction, machine, context, output) = signature(&route.sig.output)?;
    let body = Ident::new("__VihacoRouteBody", Span::mixed_site());
    let runtime = quote!(#root::runtime::route::generated);
    let mut emitter = Emitter::new(&runtime);
    let mut code = TokenStream::new();
    for (edge, region) in route_ir {
        if let Some(gated) = edge {
            emitter.handoff(emitter.nodes - 1, emitter.nodes, gated, &mut code);
        }
        match region {
            Region::Operation(operation) => emitter.operation(&operation, &mut code),
            Region::Fork {
                split,
                publish,
                validate,
                publish_edge,
                validate_edge,
            } => {
                emitter.fork(
                    &split,
                    &publish,
                    &validate,
                    publish_edge,
                    validate_edge,
                    &mut code,
                );
            }
        }
    }
    let nodes = emitter.nodes;
    let edges = emitter.edges.iter().map(|(from, to)| quote!((#from, #to)));
    let controls = emitter
        .controls
        .iter()
        .map(|(from, to)| quote!((#from, #to)));
    *declaration = syn::parse2(quote! {{
        struct #body;
        impl #runtime::Body<#machine, #instruction, #context> for #body {
            type Output = #output;
            const NODES: usize = #nodes;
            const EDGES: &'static [(usize, usize)] = &[#(#edges),*];
            const CONTROLS: &'static [(usize, usize)] = &[#(#controls),*];

            async fn run<Q: #root::runtime::route::RoutePolicy>(
                machine: &mut #machine,
                instruction: &#instruction,
                _context: &#context,
                policy: &Q,
            ) -> #root::runtime::eyre::Result<Self::Output> {
                #code
                Ok(value)
            }
        }

        #runtime::Declaration::new(#declaration, #body)
    }})?;
    Ok(())
}

fn signature(output: &ReturnType) -> Result<(&Type, &Type, &Type, &Type)> {
    if let ReturnType::Type(_, ty) = output
        && let Type::ImplTrait(opaque) = ty.as_ref()
    {
        for bound in &opaque.bounds {
            if let TypeParamBound::Trait(bound) = bound
                && let Some(segment) = bound.path.segments.last()
                && matches!(
                    segment.ident.to_string().as_str(),
                    "RouteDeclaration" | "StaticRouteDeclaration"
                )
                && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
            {
                let types: Vec<_> = args
                    .args
                    .iter()
                    .filter_map(|arg| {
                        if let GenericArgument::Type(ty) = arg {
                            Some(ty)
                        } else {
                            None
                        }
                    })
                    .collect();
                if let [instruction, machine, context] = types.as_slice() {
                    for arg in &args.args {
                        if let GenericArgument::Constraint(path) = arg
                            && path.ident == "Path"
                        {
                            for bound in &path.bounds {
                                if let TypeParamBound::Trait(bound) = bound
                                    && let Some(segment) = bound.path.segments.last()
                                    && segment.ident == "FuturePath"
                                    && let syn::PathArguments::AngleBracketed(args) =
                                        &segment.arguments
                                    && let Some(output) = args.args.iter().find_map(|arg| {
                                        if let GenericArgument::AssocType(output) = arg
                                            && output.ident == "Output"
                                        {
                                            Some(&output.ty)
                                        } else {
                                            None
                                        }
                                    })
                                {
                                    return Ok((instruction, machine, context, output));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Err(Error::new_spanned(
        output,
        "compiled routes require RouteDeclaration<I, M, C, Path: FuturePath<M, I, C, Output = T>>",
    ))
}

enum Region<'a> {
    Operation(Operation<'a>),
    Fork {
        split: Operation<'a>,
        publish: Operation<'a>,
        validate: Operation<'a>,
        publish_edge: bool,
        validate_edge: bool,
    },
}

struct Operation<'a> {
    name: &'a Ident,
    types: Option<&'a syn::AngleBracketedGenericArguments>,
    annotated: bool,
    stage: Option<&'a Type>,
    after: Option<&'a Type>,
}

fn read_route(expr: &Expr) -> Result<Vec<(Option<bool>, Region<'_>)>> {
    let mut regions = Vec::new();
    let mut head = expr;
    while let Expr::MethodCall(method) = head {
        if method.method == "begin"
            && method.args.len() == 1
            && named_call(&method.receiver, "step_graph").is_some()
        {
            regions.push((None, read_region(&method.args[0])?));
            regions.reverse();
            return Ok(regions);
        }
        let (edge, next) = connection(method)?;
        regions.push((Some(edge), read_region(next)?));
        head = &method.receiver;
    }
    Err(Error::new_spanned(
        head,
        "expected a visible step_graph builder chain",
    ))
}

fn read_region(expr: &Expr) -> Result<Region<'_>> {
    if let Some(fork) = named_call(expr, "fork_join")
        && fork.args.len() == 1
        && let Expr::MethodCall(second) = &fork.args[0]
        && let Expr::MethodCall(first) = second.receiver.as_ref()
    {
        let split = read_operation(&first.receiver)?;
        let (publish_edge, publish) = connection(first)?;
        let (validate_edge, validate) = connection(second)?;
        let publish = read_operation(publish)?;
        let validate = read_operation(validate)?;
        if split.name == "duplicate"
            && publish.stage.is_none()
            && validate.after.is_none()
            && let (Some(after), Some(stage)) = (publish.after, validate.stage)
            && after == stage
        {
            return Ok(Region::Fork {
                split,
                publish,
                validate,
                publish_edge,
                validate_edge,
            });
        }
        return Err(Error::new_spanned(
            expr,
            "compiled fork expects a duplicate and a first branch depending on the second",
        ));
    }
    let operation = read_operation(expr)?;
    if operation.after.is_some() {
        return Err(Error::new_spanned(
            expr,
            "this control dependency needs the typed executor",
        ));
    }
    Ok(Region::Operation(operation))
}

fn connection(method: &ExprMethodCall) -> Result<(bool, &Expr)> {
    if method.method == "then" && method.args.len() == 1 {
        return Ok((false, &method.args[0]));
    }
    if method.method == "then_via" && method.args.len() == 2 {
        let mut edge = &method.args[0];
        let mut annotated = false;
        while let Expr::MethodCall(call) = edge {
            if call.method == "annotate" {
                annotated = true;
            } else if call.method != "named" {
                return Err(Error::new_spanned(call, "unsupported edge modifier"));
            }
            edge = &call.receiver;
        }
        if named_call(edge, "edge").is_some() {
            return Ok((annotated, &method.args[1]));
        }
    }
    Err(Error::new_spanned(
        method,
        "expected then or then_via on a visible builder",
    ))
}

fn named_call<'a>(expr: &'a Expr, name: &str) -> Option<&'a ExprCall> {
    if let Expr::Call(call) = expr
        && let Expr::Path(path) = call.func.as_ref()
        && path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == name)
    {
        Some(call)
    } else {
        None
    }
}

fn read_operation(mut expr: &Expr) -> Result<Operation<'_>> {
    let mut annotated = false;
    let mut stage = None;
    let mut after = None;
    while let Expr::MethodCall(method) = expr {
        match method.method.to_string().as_str() {
            "annotate" => annotated = true,
            "named" => {}
            "stage" if stage.is_none() => stage = key(method),
            "after" if after.is_none() => after = key(method),
            _ => {
                return Err(Error::new_spanned(
                    method,
                    "unsupported compiled operation modifier",
                ));
            }
        }
        expr = &method.receiver;
    }
    if let Expr::Call(call) = expr
        && let Expr::Path(path) = call.func.as_ref()
        && let Some(segment) = path.path.segments.last()
        && matches!(
            segment.ident.to_string().as_str(),
            "prepare_message_at"
                | "execute_instruction_at"
                | "apply_effect_at"
                | "await_work"
                | "duplicate"
        )
    {
        let types = match &segment.arguments {
            syn::PathArguments::AngleBracketed(args) => Some(args),
            _ => None,
        };
        let arity = match segment.ident.to_string().as_str() {
            "prepare_message_at" => 2,
            "execute_instruction_at" | "apply_effect_at" => 1,
            _ => 0,
        };
        if types.map_or(0, |arguments| arguments.args.len()) != arity {
            return Err(Error::new_spanned(
                segment,
                "unexpected type arguments for compiled operation",
            ));
        }
        return Ok(Operation {
            name: &segment.ident,
            types,
            annotated,
            stage,
            after,
        });
    }
    Err(Error::new_spanned(
        expr,
        "unsupported compiled route operation",
    ))
}

fn key(method: &ExprMethodCall) -> Option<&Type> {
    match method.turbofish.as_ref()?.args.first()? {
        GenericArgument::Type(key) => Some(key),
        _ => None,
    }
}

struct Emitter<'a> {
    runtime: &'a TokenStream,
    nodes: usize,
    edges: Vec<(usize, usize)>,
    controls: Vec<(usize, usize)>,
}

impl<'a> Emitter<'a> {
    fn new(runtime: &'a TokenStream) -> Self {
        Self {
            runtime,
            nodes: 0,
            edges: Vec::new(),
            controls: Vec::new(),
        }
    }

    fn handoff(&mut self, from: usize, to: usize, annotated: bool, code: &mut TokenStream) {
        let id = self.edges.len();
        self.edges.push((from, to));
        if annotated {
            let runtime = self.runtime;
            code.extend(quote!(#runtime::deliver(policy, #id).await;));
        }
    }

    fn operation(&mut self, operation: &Operation<'_>, code: &mut TokenStream) {
        let runtime = self.runtime;
        let id = self.nodes;
        self.nodes += 1;
        if operation.annotated {
            code.extend(quote!(#runtime::admit(policy, #id).await;));
        }

        let fields = operation.types.map(|types| &types.args);
        let name = operation.name.to_string();
        let expression = match name.as_str() {
            "prepare_message_at" => {
                let types = fields.expect("checked builder requires field and message");
                let field = &types[0];
                let message = &types[1];
                quote!(#runtime::prepare::<_, #field, _, _, #message>(machine, instruction, _context)?)
            }
            "execute_instruction_at" => {
                let field = &fields.expect("checked builder requires a field")[0];
                quote!(#runtime::execute::<_, #field, _, _>(machine, instruction, value)?)
            }
            "apply_effect_at" => {
                let field = &fields.expect("checked builder requires a field")[0];
                quote!(#runtime::apply::<_, #field, _>(machine, value)?)
            }
            "await_work" => quote!(#runtime::WorkHandle::wait(value).await?),
            "duplicate" => quote!(#runtime::duplicate(value)),
            _ => unreachable!("operation validated during collection"),
        };
        code.extend(quote!(let value = #expression;));
    }

    fn fork(
        &mut self,
        split: &Operation<'_>,
        publish: &Operation<'_>,
        validate: &Operation<'_>,
        publish_edge: bool,
        validate_edge: bool,
        code: &mut TokenStream,
    ) {
        let runtime = self.runtime;
        let split_id = self.nodes;
        self.operation(split, code);
        let publish_id = self.nodes;
        let mut delivery = TokenStream::new();
        self.handoff(split_id, publish_id, publish_edge, &mut delivery);
        let mut publication = TokenStream::new();
        self.operation(publish, &mut publication);
        let validate_id = self.nodes;
        let mut validation = TokenStream::new();
        self.handoff(split_id, validate_id, validate_edge, &mut validation);
        self.operation(validate, &mut validation);
        // The synthetic join and its incoming edges are unannotated.
        let join_id = self.nodes;
        self.nodes += 1;
        self.edges
            .extend([(publish_id, join_id), (validate_id, join_id)]);
        self.controls.push((validate_id, publish_id));
        code.extend(quote! {
            let (publish_input, validate_input) = value;
            let (value, validated) = #runtime::join_branches(
                async {
                    #delivery
                    Ok(publish_input)
                },
                async {
                    let value = validate_input;
                    #validation
                    Ok(value)
                },
            ).await?;
            #publication
            let value = (value, validated);
        });
    }
}
