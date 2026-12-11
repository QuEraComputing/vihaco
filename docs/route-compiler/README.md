# Route compiler

For machine authors and backend implementers, the [routing guide](../src/pages/guide/routes.md) walks from a typed instruction graph through binding, provider composition, virtual scheduling and stream retirement.

For compiler contributors, start with [declaration validation](validation.md), then follow [lowering, optimization and emission](compiled-bodies.md). The [implementation notes](implementation-notes.md) record decisions, benchmark results, failures encountered and how to reproduce the comparisons.

## Review order

| PR | Change |
| --- | --- |
| [232](https://github.com/QuEraComputing/vihaco/pull/232) | Validate route declarations and document the type-level proof |
| [233](https://github.com/QuEraComputing/vihaco/pull/233) | Compile synchronous and asynchronous bodies |
| [234](https://github.com/QuEraComputing/vihaco/pull/234) | Bind backend-specific admission and delivery hooks |
| [235](https://github.com/QuEraComputing/vihaco/pull/235) | Compose field-qualified handlers and check dispatch |
| [236](https://github.com/QuEraComputing/vihaco/pull/236) | Schedule independently observable virtual streams |
| [237](https://github.com/QuEraComputing/vihaco/pull/237) | Drive composed routes through the checked instruction stream |

The [backend scheduling design](backend-scheduling/README.md) assigns each change and its documentation to its owning branch. The [original route compiler plan](https://github.com/QuEraComputing/vihaco/blob/62cd9285/docs/route-compiler/README.md) records the initial stack design.
