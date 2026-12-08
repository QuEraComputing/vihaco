// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Collect the visible builder, then emit its descriptor and executable body.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Error, Expr, ExprCall, ExprMethodCall, GenericArgument, GenericParam, ItemFn, Path, Result,
    ReturnType, Stmt, Type, TypeParamBound,
};

pub(crate) fn emit(route: &mut ItemFn, root: &Path, sync: bool) -> Result<()> {
    let Some(Stmt::Expr(declaration, None)) = route.block.stmts.last_mut() else {
        return Err(Error::new_spanned(
            &route.block,
            "expected a tail route builder expression",
        ));
    };
    let path = read_route(declaration)?;
    let (instruction, machine, context, output) = signature(&route.sig.output, sync)?;
    let body = Ident::new("__VihacoRouteBody", Span::mixed_site());
    let policy_type = Ident::new("__VihacoRoutePolicy", Span::mixed_site());
    let api = quote!(#root::runtime::route);
    let runtime = quote!(#api::generated);
    let generics = &route.sig.generics;
    let mut type_parameters = Vec::new();
    for parameter in &generics.params {
        let GenericParam::Type(parameter) = parameter else {
            return Err(Error::new_spanned(
                parameter,
                "compiled route functions support type parameters",
            ));
        };
        type_parameters.push(&parameter.ident);
    }
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let turbofish = ty_generics.as_turbofish();

    let mut emitter = Emitter {
        api: &api,
        runtime: &runtime,
        sync,
        nodes: Vec::new(),
        edges: Vec::new(),
        controls: Vec::new(),
    };
    let (code, _) = emitter.path(&path, None, None)?;
    let nodes = &emitter.nodes;
    let edges = &emitter.edges;
    let controls = &emitter.controls;
    let execution = if sync {
        quote! {
            impl #impl_generics #runtime::SyncBody<#machine, #instruction, #context>
                for #body #ty_generics #where_clause
            {
                type Output = #output;

                #[inline]
                fn run(
                    machine: &mut #machine,
                    instruction: &#instruction,
                    _context: &#context,
                ) -> #root::runtime::eyre::Result<Self::Output> {
                    #code
                    Ok(value)
                }
            }
        }
    } else {
        quote! {
            impl #impl_generics #runtime::Body<#machine, #instruction, #context>
                for #body #ty_generics #where_clause
            {
                type Output = #output;

                async fn run<#policy_type: #api::RoutePolicy>(
                    machine: &mut #machine,
                    instruction: &#instruction,
                    _context: &#context,
                    policy: &#policy_type,
                ) -> #root::runtime::eyre::Result<Self::Output> {
                    #code
                    Ok(value)
                }
            }
        }
    };
    *declaration = syn::parse2(quote! {{
        struct #body #impl_generics (::core::marker::PhantomData<fn() -> (#(#type_parameters,)*)>)
            #where_clause;
        impl #impl_generics #runtime::Descriptor for #body #ty_generics #where_clause {
            const TOPOLOGY: &'static #api::CompiledTopology = &#api::CompiledTopology::new(
                &[#(#nodes),*],
                &[#(#edges),*],
                &[#(#controls),*],
            );
        }
        #execution
        #runtime::Declaration::new(|| #declaration, #body #turbofish (::core::marker::PhantomData))
    }})?;
    Ok(())
}

fn signature(output: &ReturnType, sync: bool) -> Result<(&Type, &Type, &Type, &Type)> {
    let path_trait = if sync {
        "SynchronousPath"
    } else {
        "FuturePath"
    };
    let ReturnType::Type(_, ty) = output else {
        return Err(Error::new_spanned(
            output,
            "expected an opaque route declaration",
        ));
    };
    if let Type::ImplTrait(opaque) = ty.as_ref() {
        for bound in &opaque.bounds {
            if let TypeParamBound::Trait(bound) = bound
                && let Some(segment) = bound.path.segments.last()
                && matches!(
                    segment.ident.to_string().as_str(),
                    "RouteDeclaration" | "StaticRouteDeclaration"
                )
                && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
                && let [
                    GenericArgument::Type(instruction),
                    GenericArgument::Type(machine),
                    GenericArgument::Type(context),
                    GenericArgument::Constraint(path),
                ] = args.args.iter().collect::<Vec<_>>().as_slice()
                && path.ident == "Path"
            {
                for bound in &path.bounds {
                    if let TypeParamBound::Trait(bound) = bound
                        && let Some(segment) = bound.path.segments.last()
                        && segment.ident == path_trait
                        && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
                    {
                        for arg in &args.args {
                            if let GenericArgument::AssocType(output) = arg
                                && output.ident == "Output"
                            {
                                return Ok((instruction, machine, context, &output.ty));
                            }
                        }
                    }
                }
            }
        }
    }
    Err(Error::new_spanned(
        output,
        format!(
            "compiled routes require RouteDeclaration<I, M, C, Path: {path_trait}<M, I, C, Output = T>>"
        ),
    ))
}

#[derive(Default)]
struct Site<'a> {
    name: Option<&'a Expr>,
    annotations: Vec<&'a Type>,
}

struct Operation<'a> {
    name: &'a Ident,
    types: Vec<&'a GenericArgument>,
    site: Site<'a>,
    stage: Option<&'a Type>,
    after: Option<&'a Type>,
}

enum Region<'a> {
    Operation(Operation<'a>),
    Fork {
        split: Operation<'a>,
        arms: Vec<(Site<'a>, Chain<'a>)>,
        joined: bool,
    },
}

type Chain<'a> = Vec<(Site<'a>, Region<'a>)>;

fn read_route(expr: &Expr) -> Result<Chain<'_>> {
    let mut regions = Vec::new();
    let mut head = expr;
    while let Expr::MethodCall(method) = head {
        if method.method == "begin"
            && method.args.len() == 1
            && named_call(&method.receiver, "step_graph").is_some()
        {
            regions.push((Site::default(), read_region(&method.args[0])?));
            regions.reverse();
            return Ok(regions);
        }
        let (edge, next) = connection(method)?;
        regions.push((edge, read_region(next)?));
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
    {
        return read_fork(&fork.args[0], true);
    }
    if is_terminal_fork(expr) {
        return read_fork(expr, false);
    }
    read_operation(expr).map(Region::Operation)
}

fn is_terminal_fork(expr: &Expr) -> bool {
    let mut head = expr;
    while let Expr::MethodCall(method) = head {
        head = &method.receiver;
    }
    named_call(head, "split_with").is_some()
        || named_call(head, "duplicate").is_some()
            && matches!(expr, Expr::MethodCall(method) if method.method == "then" || method.method == "then_via")
}

fn read_fork(mut expr: &Expr, joined: bool) -> Result<Region<'_>> {
    let mut arms = Vec::new();
    while let Expr::MethodCall(method) = expr {
        if method.method != "then" && method.method != "then_via" {
            break;
        }
        let (site, arm) = connection(method)?;
        arms.push((site, read_chain(arm)?));
        expr = &method.receiver;
    }
    arms.reverse();
    let split = if let Some(split) = named_call(expr, "split_with")
        && split.args.len() == 1
    {
        read_operation(&split.args[0])?
    } else {
        read_operation(expr)?
    };
    Ok(Region::Fork {
        split,
        arms,
        joined,
    })
}

fn read_chain(mut expr: &Expr) -> Result<Chain<'_>> {
    if is_terminal_fork(expr) {
        return Ok(vec![(Site::default(), read_fork(expr, false)?)]);
    }
    let mut chain = Vec::new();
    while let Expr::MethodCall(method) = expr {
        if method.method != "then" && method.method != "then_via" {
            break;
        }
        let (site, step) = connection(method)?;
        chain.push((site, read_region(step)?));
        expr = &method.receiver;
    }
    chain.push((Site::default(), read_region(expr)?));
    chain.reverse();
    Ok(chain)
}

fn connection(method: &ExprMethodCall) -> Result<(Site<'_>, &Expr)> {
    if method.method == "then" && method.args.len() == 1 {
        return Ok((Site::default(), &method.args[0]));
    }
    if method.method == "then_via" && method.args.len() == 2 {
        let mut edge = &method.args[0];
        let mut site = Site::default();
        while let Expr::MethodCall(call) = edge {
            if !read_site(call, &mut site) {
                return Err(Error::new_spanned(call, "unsupported edge modifier"));
            }
            edge = &call.receiver;
        }
        if named_call(edge, "edge").is_some() {
            site.annotations.reverse();
            return Ok((site, &method.args[1]));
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

fn read_site<'a>(method: &'a ExprMethodCall, site: &mut Site<'a>) -> bool {
    if method.method == "annotate"
        && let Some(tag) = key(method)
    {
        site.annotations.push(tag);
        true
    } else if method.method == "named" && site.name.is_none() && method.args.len() == 1 {
        site.name = method.args.first();
        true
    } else {
        false
    }
}

fn read_operation(mut expr: &Expr) -> Result<Operation<'_>> {
    let mut site = Site::default();
    let mut stage = None;
    let mut after = None;
    while let Expr::MethodCall(method) = expr {
        if method.method == "stage" && stage.is_none() {
            stage = key(method);
        } else if method.method == "after" && after.is_none() {
            after = key(method);
        } else if !read_site(method, &mut site) {
            return Err(Error::new_spanned(
                method,
                "unsupported compiled operation modifier",
            ));
        }
        expr = &method.receiver;
    }
    if let Expr::Call(call) = expr
        && let Expr::Path(path) = call.func.as_ref()
        && let Some(segment) = path.path.segments.last()
    {
        let arity = match segment.ident.to_string().as_str() {
            "prepare_message_at" | "build_message_at" => 2,
            "execute_instruction_at" | "apply_effect_at" | "handle_effect_at" | "attribute_to" => 1,
            "await_work" | "duplicate" => 0,
            _ => {
                return Err(Error::new_spanned(
                    expr,
                    "unsupported compiled route operation",
                ));
            }
        };
        let types: Vec<_> = match &segment.arguments {
            syn::PathArguments::AngleBracketed(args) => args.args.iter().collect(),
            _ => Vec::new(),
        };
        if types.len() == arity {
            site.annotations.reverse();
            return Ok(Operation {
                name: &segment.ident,
                types,
                site,
                stage,
                after,
            });
        }
        return Err(Error::new_spanned(
            segment,
            "unexpected type arguments for compiled operation",
        ));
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

#[derive(Clone, Copy)]
struct Output<'a> {
    node: usize,
    origin: Option<&'a GenericArgument>,
}

struct Emitter<'a> {
    api: &'a TokenStream,
    runtime: &'a TokenStream,
    sync: bool,
    nodes: Vec<TokenStream>,
    edges: Vec<TokenStream>,
    controls: Vec<TokenStream>,
}

impl<'a> Emitter<'_> {
    fn path(
        &mut self,
        chain: &Chain<'a>,
        mut predecessor: Option<Output<'a>>,
        incoming: Option<&Site<'a>>,
    ) -> Result<(TokenStream, Output<'a>)> {
        let mut code = TokenStream::new();
        for (index, (site, region)) in chain.iter().enumerate() {
            if let Some(output) = predecessor {
                let site = if index == 0 {
                    incoming.unwrap_or(site)
                } else {
                    site
                };
                self.handoff(output.node, self.nodes.len(), site, &mut code);
            }
            let output = match region {
                Region::Operation(op) => {
                    if op.after.is_some() {
                        return Err(Error::new_spanned(
                            op.name,
                            "unsupported compiled control dependency",
                        ));
                    }
                    self.operation(op, predecessor.and_then(|out| out.origin), &mut code)?
                }
                Region::Fork {
                    split,
                    arms,
                    joined,
                } => {
                    let source =
                        self.operation(split, predecessor.and_then(|out| out.origin), &mut code)?;
                    if self.sync {
                        self.sync_fork(source, arms, *joined, &mut code)?
                    } else {
                        self.await_fork(source, arms, *joined, &mut code)?
                    }
                }
            };
            predecessor = Some(output);
        }
        Ok((code, predecessor.expect("nonempty chain")))
    }

    fn handoff(&mut self, from: usize, to: usize, site: &Site<'_>, code: &mut TokenStream) {
        let api = self.api;
        let name = optional(site.name.map(|name| quote!(#name)));
        let annotations = self.annotations(site);
        self.edges.push(quote!(#api::CompiledEdge {
            from: #api::NodeId(#from),
            to: #api::NodeId(#to),
            site_name: #name,
            annotations: #annotations,
        }));
        if !self.sync {
            let tags = &site.annotations;
            code.extend(quote!(#(policy.deliver::<#tags>().await;)*));
        }
    }

    fn annotations(&self, site: &Site<'_>) -> TokenStream {
        let api = self.api;
        let runtime = self.runtime;
        let tags = &site.annotations;
        quote!(#api::CompiledAnnotations::new(&[#(#runtime::CompiledTag::of::<#tags>()),*]))
    }

    fn node(
        &mut self,
        label: &str,
        site: &Site<'a>,
        field: Option<&GenericArgument>,
        source: Option<&GenericArgument>,
        stage: Option<&Type>,
    ) -> usize {
        let api = self.api;
        let name = optional(site.name.map(|name| quote!(#name)));
        let field = optional(field.map(|field| quote!(::core::any::type_name::<#field>)));
        let source = optional(source.map(|source| quote!(::core::any::type_name::<#source>)));
        let annotations = self.annotations(site);
        let key = stage.map(|stage| quote!(.with_key::<#stage>()));
        let id = self.nodes.len();
        self.nodes.push(
            quote!(#api::CompiledNode::new(#label, #name, #field, #source, #annotations)#key),
        );
        id
    }

    fn operation(
        &mut self,
        op: &Operation<'a>,
        origin: Option<&'a GenericArgument>,
        code: &mut TokenStream,
    ) -> Result<Output<'a>> {
        let runtime = self.runtime;
        let field = op.types.first().copied();
        let (label, source, new_origin, expression) = match op.name.to_string().as_str() {
            "prepare_message_at" | "build_message_at" => {
                let message = op.types[1];
                let (label, helper) = if op.name == "prepare_message_at" {
                    ("prepare message", quote!(prepare))
                } else {
                    ("build message", quote!(build))
                };
                (
                    label,
                    None,
                    origin,
                    quote!(#runtime::#helper::<_, #field, _, _, #message>(machine, instruction, _context)?),
                )
            }
            "execute_instruction_at" => (
                "execute instruction",
                None,
                field,
                quote!(#runtime::execute::<_, #field, _, _>(machine, instruction, value)?),
            ),
            "apply_effect_at" => (
                "apply effect",
                None,
                field,
                quote!(#runtime::apply::<_, #field, _>(machine, value)?),
            ),
            "handle_effect_at" => {
                let source = origin.ok_or_else(|| {
                    Error::new_spanned(op.name, "effect handler requires a source field")
                })?;
                (
                    "handle composite effect",
                    origin,
                    field,
                    quote!(#runtime::handle::<_, #source, #field, _, _>(machine, value, _context)?),
                )
            }
            "attribute_to" => ("attribute payload", None, field, quote!(value)),
            "await_work" if !self.sync => (
                "await completion",
                None,
                origin,
                quote!(#runtime::WorkHandle::wait(value).await?),
            ),
            "await_work" => {
                return Err(Error::new_spanned(
                    op.name,
                    "await_work requires an asynchronous compiled route",
                ));
            }
            "duplicate" => (
                "duplicate payload",
                None,
                origin,
                quote!(#runtime::duplicate(value)),
            ),
            _ => unreachable!("operation checked while collecting the route"),
        };
        let node = self.node(label, &op.site, field, source, op.stage);
        if !self.sync {
            let tags = &op.site.annotations;
            code.extend(quote!(#(policy.admit::<#tags>().await;)*));
        }
        code.extend(quote!(let value = #expression;));
        Ok(Output {
            node,
            origin: new_origin,
        })
    }

    fn sync_fork(
        &mut self,
        source: Output<'a>,
        arms: &[(Site<'a>, Chain<'a>)],
        joined: bool,
        code: &mut TokenStream,
    ) -> Result<Output<'a>> {
        let bindings: Vec<_> = (0..arms.len())
            .map(|index| format_ident!("__vihaco_arm_{index}"))
            .collect();
        let mode = if joined {
            quote!(let value = (#(#bindings,)*);)
        } else {
            quote!(let value = ();)
        };
        code.extend(quote!(let (#(#bindings,)*) = value;));
        let mut exits = Vec::new();
        for ((site, chain), binding) in arms.iter().zip(&bindings) {
            let (body, exit) = self.path(chain, Some(source), Some(site))?;
            exits.push(exit.node);
            let dest = if joined { quote!(#binding) } else { quote!(()) };
            code.extend(quote! {
                let #dest = {
                    let value = #binding;
                    #body
                    value
                };
            });
        }
        code.extend(mode);
        if joined {
            Ok(self.join(&exits, code))
        } else {
            Ok(source)
        }
    }

    fn await_fork(
        &mut self,
        source: Output<'a>,
        arms: &[(Site<'a>, Chain<'a>)],
        joined: bool,
        code: &mut TokenStream,
    ) -> Result<Output<'a>> {
        let [(left_edge, left), (right_edge, right)] = arms else {
            return Err(Error::new(
                Span::call_site(),
                "compiled async forks require two branches",
            ));
        };
        let ([(_, Region::Operation(publish))], [(_, Region::Operation(validate))]) =
            (left.as_slice(), right.as_slice())
        else {
            return Err(Error::new(
                Span::call_site(),
                "compiled async forks require one operation per arm",
            ));
        };
        if !joined
            || publish.after.is_none()
            || publish.after != validate.stage
            || validate.after.is_some()
        {
            return Err(Error::new_spanned(
                publish.name,
                "compiled async fork requires the first arm to depend on the second",
            ));
        }

        let api = self.api;
        let runtime = self.runtime;
        let mut delivery = TokenStream::new();
        self.handoff(source.node, self.nodes.len(), left_edge, &mut delivery);
        let mut publication = TokenStream::new();
        let publish = self.operation(publish, source.origin, &mut publication)?;
        let mut validation = TokenStream::new();
        self.handoff(source.node, self.nodes.len(), right_edge, &mut validation);
        let validate = self.operation(validate, source.origin, &mut validation)?;
        let from = validate.node;
        let to = publish.node;
        self.controls.push(quote!(#api::ControlEdge { prerequisite: #api::NodeId(#from), dependent: #api::NodeId(#to) }));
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
        Ok(self.join(&[publish.node, validate.node], code))
    }

    fn join(&mut self, exits: &[usize], code: &mut TokenStream) -> Output<'a> {
        let site = Site::default();
        let node = self.node("join results", &site, None, None, None);
        for &exit in exits {
            self.handoff(exit, node, &site, code);
        }
        Output { node, origin: None }
    }
}

fn optional(value: Option<TokenStream>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}
