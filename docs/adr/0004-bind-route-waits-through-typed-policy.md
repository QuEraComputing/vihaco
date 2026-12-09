---
status: accepted
---

# Bind annotation waits through typed backend policy

An annotation is typed metadata on a stage or payload edge. Compiled
routes translate it into a typed call to `RoutePolicy`. The backend
supplies the policy, which decides how to wait and owns any timer, readiness
notification, or I/O state the wait requires.

A stage annotation becomes `admit::<A>()` before the operation starts.
A handoff annotation becomes `deliver::<A>()` before the consumer receives
the payload. These are distinct from success prerequisites. For example,
the job route gives publication a sample through its payload edge and
requires validation success through a control edge. The transfer wait and
validation can make progress independently. Publication requires both.

The earlier plan bound named sites to gates and produced a gate plan at
setup. That supported a configurable host but required a separate binding
and execution convention. The compiled example uses annotation types in
the generated calls. The example policies specialize identity checks on
static annotation keys in const expressions and reuse one policy value.
Dynamic state such as a timer deadline is created only when the chosen
policy needs it. The unit policy supplies immediate waits.

The performance requirement is to remove per-invocation graph resolution
and gate lookup from this path. It leaves concrete costs such as future
size, device work, and backend wakeups to measurement through the actual
entry point.

[Earlier annotation binding proposal](https://github.com/QuEraComputing/vihaco/blob/1ba09f27/design/annotated-step-routes/part-5-annotation-binding-walkthrough.md) ·
[Typed wait implementation](https://github.com/QuEraComputing/vihaco/commit/aa6eb7b7) ·
[Job policy](../../crates/vihaco-stdlib/examples/compiled_route_future/backend/simulator.rs)
