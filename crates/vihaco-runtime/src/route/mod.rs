// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Typed declarations and topology inspection for instruction steps.
//!
//! Use [step_graph] to declare preparation, one execution, and effect delivery.
//! [StepBuilder::finish] checks the path against the machine and context types
//! and returns a zero-sized route. [StepBuilder::registered_topology] projects
//! the same path with its authored names for host configuration.
//!
//! Use `#[route(compile)]` to generate an executable declaration.
//! [AsyncCompiledRouteDeclaration::bind_async] borrows the instruction, context and policy.
//! Calling the result with a mutable machine creates the future a backend polls.
//! Async operations and [await_work] may suspend it while retaining the payload
//! for the next stage. [SyncCompiledRouteDeclaration::bind_sync] returns a direct
//! callable for a synchronous graph whose policy hooks all return ready waits.
//!
//! Give an operation a typed identity with `stage::<Key>()` and add a
//! prerequisite with `after::<Key>()`. At setup, [Topology::control_edges]
//! resolves these prerequisites independently of payload edges. A return bound of
//! [StaticRouteDeclaration] also checks the dependencies at the route definition.

// Keep tuple arities consistent across construction, inspection, and execution.
macro_rules! for_each_branch_tuple {
    ($implement:ident) => {
        $implement!((A, IA, a, 0), (B, IB, b, 1));
        $implement!((A, IA, a, 0), (B, IB, b, 1), (C, IC, c, 2));
        $implement!((A, IA, a, 0), (B, IB, b, 1), (C, IC, c, 2), (D, ID, d, 3));
        $implement!(
            (A, IA, a, 0),
            (B, IB, b, 1),
            (C, IC, c, 2),
            (D, ID, d, 3),
            (E, IE, e, 4)
        );
        $implement!(
            (A, IA, a, 0),
            (B, IB, b, 1),
            (C, IC, c, 2),
            (D, ID, d, 3),
            (E, IE, e, 4),
            (F, IF, f, 5)
        );
        $implement!(
            (A, IA, a, 0),
            (B, IB, b, 1),
            (C, IC, c, 2),
            (D, ID, d, 3),
            (E, IE, e, 4),
            (F, IF, f, 5),
            (G, IG, g, 6)
        );
        $implement!(
            (A, IA, a, 0),
            (B, IB, b, 1),
            (C, IC, c, 2),
            (D, ID, d, 3),
            (E, IE, e, 4),
            (F, IF, f, 5),
            (G, IG, g, 6),
            (H, IH, h, 7)
        );
    };
}

mod annotations;
mod builder;
mod compiled;
mod control;
mod inspection;
mod operations;
mod payload;
mod static_graph;

pub use annotations::{Annotation, Metadata};
pub use builder::{
    Edge, Fork, Plan, Route, RouteDeclaration, Start, StepBuilder, edge, fork_join, split_with,
    step_graph,
};
#[doc(hidden)]
pub use compiled::join_delivery;
pub use compiled::{
    Admit, AsyncCompiledRouteDeclaration, AsyncRouteBody, Compiled, CompiledEdge, CompiledNode,
    CompiledSite, CompiledTag, CompiledTopology, Deliver, RouteBodyMetadata, RoutePolicy,
    SyncCompiledRouteDeclaration, SyncRouteBody,
};
pub use control::ControlEdge;
pub use inspection::{EdgeId, Link, NodeId, Topology, Vertex};
pub use operations::{
    WorkHandle, apply_effect_at, async_apply_effect_at, async_build_message_at,
    async_handle_effect_at, async_prepare_message_at, attribute_to, await_work, build_message_at,
    duplicate, execute_async_instruction_at, execute_instruction_at, handle_effect_at,
    prepare_message_at,
};
pub use static_graph::{KeyNext, KeyZero, StaticRouteDeclaration};
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::route;
