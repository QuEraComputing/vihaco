# Binding backend policy to route annotations

In [Compiling a job route](part-5-compilation-walkthrough.md), `RunJob` submits work, waits for an output, validates it, and publishes it. Here the simulator delays validation and the handoff to publication. The route still declares the payload flow and the validation prerequisite. Part 4 already provides the annotations, names, and topology projection. The registration and timing APIs below are proposed Part 5 additions.

## 1. Mark the two places the backend can configure

Use `.annotate::<Tag>()` to attach typed metadata to a node or edge. Use `.named(...)` to give the host a name for a particular occurrence. Use `.stage::<Key>()` and `.after::<Key>()` to express a prerequisite inside the route. In this example, `Validated` identifies the validator's successful completion, while `"validate"` is the name the simulator uses to configure its start time. [Node annotations and names](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/builder.rs#L79-L96) · [Stage keys and prerequisites](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/builder.rs#L102-L124)

`OutputTransfer` classifies a handoff. Several routes can attach it wherever they transfer job outputs. A timing profile can assign delays to that class without putting a number of ticks into each route declaration. Part 4's `Annotation` associates a tag type with a static value. [Annotation trait](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/annotations.rs#L15-L25)

```rust
enum TransferClass {
    Output,
}

struct OutputTransfer;

impl Annotation for OutputTransfer {
    type Value = TransferClass;
    const VALUE: &'static TransferClass = &TransferClass::Output;
}

let declaration = step_graph::<RunJob>()
    .begin(prepare_message_at::<WorkerField, NoMessage>())
    .then(execute_instruction_at::<WorkerField>())
    .then(await_work())
    .then(fork_join(
        duplicate()
            .then_via(
                edge().named("to_publish").annotate::<OutputTransfer>(),
                handle_effect_at::<OutputField>().after::<Validated>(),
            )
            .then(
                apply_effect_at::<ValidatorField>()
                    .named("validate")
                    .stage::<Validated>(),
            ),
    ))
    .then(apply_effect_at::<RecorderField>());
```

The edge passed to the fork's `then_via` connects the split to the first operation in that branch. The publication node receives the cloned `JobOutput` through that edge and waits for validation through the control edge. The simulator can delay the first handoff while validation proceeds independently. [Fork edge construction](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/builder.rs#L218-L228) · [Fork edge projection](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/inspection.rs#L239-L249)

```mermaid
flowchart LR
    Wait["2 · Await output"] --> Split["3 · Duplicate output handle"]
    Split -->|"Edge 3 · to_publish · OutputTransfer"| Publish["4 · Publish"]
    Split -->|"Original output handle"| Validate["5 · validate · key Validated"]
    Validate -.->|"Must succeed"| Publish
    Publish --> Join["6 · Join"]
    Validate --> Join
```

## 2. Give the simulator a profile at registration

The simulator can accept a profile that covers multiple routes. A rule keyed by a tag applies wherever the tag appears on a compatible site. A named rule targets one route and occurrence. Here the default output transfer takes two ticks, and the named handoff in `run_job` takes five. The validation node gets its own start delay.

### Load a JSON profile

Save this as `sim-profile.json`. Each named override includes its route name, so a single file can configure several routes.

```json
{
  "edge_defaults": [
    { "tag": "output_transfer", "delay_delivery_ticks": 2 }
  ],
  "node_overrides": [
    { "route": "run_job", "node": "validate", "delay_start_ticks": 3 }
  ],
  "edge_overrides": [
    { "route": "run_job", "edge": "to_publish", "delay_delivery_ticks": 5 }
  ]
}
```

```rust,ignore
let json = std::fs::read_to_string("sim-profile.json")?;
let profile = sim.profile_from_json(&json)?;
```

The simulator gives supported annotation types stable names for configuration. Here `"output_transfer"` identifies `OutputTransfer`. Loading resolves that name to the same tag identity used by the Rust builder. The file can keep using `"output_transfer"` if the Rust tag moves to another module. Loading reports malformed JSON and unknown tag names. Registration checks the route-specific targets once it has their topologies.

### Build the same profile in Rust

```rust,ignore
let profile = sim.profile_builder()
    .default_edge_delay::<OutputTransfer>(2)
    .delay_node_start("run_job", "validate", 3)
    .delay_edge_delivery("run_job", "to_publish", 5)
    .build()?;
```

The builder accepts the annotation type directly. Both APIs produce the same `SimProfile`, with delays expressed in simulator ticks. Either profile goes through the same binding and validation when the route is registered.

```rust,ignore
let run_job = sim.register("run_job", declaration, &profile)?;
```

`register` would take the declaration and obtain both `registered_topology()` and the finished route from it. Part 4 already separates those operations. The topology has a name and metadata for each node or payload edge, and the finished route is a zero-sized value. Use `registered_topology()` while the declaration still has the authored names. [Topology entries](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/inspection.rs#L71-L101) · [Finish and registration projection](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/builder.rs#L521-L529)

The simulator walks that topology once, reads the tags it understands, and resolves named settings with `named_node` or `named_edge`. For the first API, each setting can have one tag-based default and one explicit override. A named override wins for that setting at that occurrence. Registration reports missing or ambiguous names, unsupported targets, and conflicting settings at the same priority. A profile spanning multiple registrations can check that every explicitly named route was registered. Part 4's single-tag and value-type lookups are enough for this example. [Tag and value lookup](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/annotations.rs#L43-L60) · [Name resolution](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/inspection.rs#L132-L148)

| Host setting | Resolved occurrence | Effective policy |
| --- | --- | --- |
| `run_job.node("validate")` | `NodeId(5)` | Start three ticks after its inputs and prerequisites make it eligible |
| `run_job.edge("to_publish")` | `EdgeId(3)`, from node `3` to node `4` | Release the payload five ticks after the split produces it |

The backend can store these settings in its own tables indexed by node and edge ID. The executable route must use the same numbering as the topology projection, including when it groups stages. The registration also identifies the particular policy. Two registrations can share one executable route type with different delays, and their shared `EdgeId(3)` refers to a setting in each registration's own table. [Route-local occurrence IDs](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/route/inspection.rs#L32-L38) · [Warehouse named-edge prototype](https://github.com/QuEraComputing/vihaco/blob/6515a032/crates/vihaco-stdlib/examples/logical_routes.rs#L86-L101)

## 3. Run the configured route through `Step`

The machine's authored `Step` obtains the registered route through `Context` and gives it to the backend. The sketch keeps the same return type and dispatch path as the compilation walkthrough. The backend has its compiled policy when issue starts, so it can use occurrence IDs directly during issue and resume. [Part 4 Step signature](https://github.com/QuEraComputing/vihaco/blob/abba82ce/crates/vihaco-runtime/src/step.rs#L17-L30)

```text
Step<RunJob>::step(machine, instruction, context) -> Result<()>:
    return context.backend.run(context.routes.run_job, machine,
                               instruction, context.program)
```

Suppose the wait succeeds and the split produces both output handles at tick 10. Validation receives its handle immediately and the simulator schedules its start for tick 13. The simulator keeps the other handle in backend-chosen storage until tick 15. Publication becomes eligible once **both** the payload is released and validation has succeeded.

| Tick | What happens |
| --- | --- |
| 10 | Split produces both handles. The simulator schedules validation for tick 13 and edge delivery for tick 15. |
| 13 | Validation starts. In this run it completes synchronously, satisfying the control prerequisite. |
| 15 | The simulator releases the publication payload. Publication is now eligible. After it succeeds, the join supplies `(PublishedId, ValidationReceipt)` to the recorder. |

```mermaid
sequenceDiagram
    participant S as Split
    participant B as Simulator
    participant V as Validate
    participant P as Publish
    S->>B: Tick 10 · Two output handles are available
    B->>B: Schedule validation for 13 and edge delivery for 15
    B->>V: Tick 13 · Start validation with its handle
    V-->>B: Validation succeeds
    Note over B,P: Publication still awaits its payload
    B->>P: Tick 15 · Release the held handle and run publication
    P-->>B: Publication succeeds
    B->>B: Join results and run the recorder
```

If a suspending validator succeeded at tick 18, publication would become eligible at tick 18. If validation failed, the invocation would fault and the backend would drop the retained payload. Either completion order satisfies the same rule. An edge delivery delay starts when the producer supplies its value. A node start delay starts when the node has its inputs and its control prerequisites have succeeded. These choices give the first simulator profile two precise operations. A model of how long an operation takes after it starts would need its own completion semantics.

## 4. Keep the policy boundaries visible to the backend

The compilation walkthrough groups the synchronous suffix after the wait into one resume call. With this profile, the simulator needs to regain control at the split, before validation, and before delivering the payload to publication. The same compiled route can expose those occurrence boundaries for a simulator and run a larger group under an immediate policy. Grouping can change how often the backend takes control while preserving the meaning of each occurrence ID, the route's dependencies, and the configured timing. For example, once publication completes at tick 15, the simulator can run the join and recorder together if there is no configured boundary between them.

Vihaco supplies the route structure and the correspondence between executable occurrences and inspected sites. The backend interprets its supported annotations, chooses the storage for a held payload, and decides when eligible work runs. Route setup performs name resolution and policy validation once. The route's typed payloads and control dependencies continue to govern which work is eligible in each invocation.
