# Compiled route execution

Vihaco routes describe how a machine executes an instruction and passes
data between components. A backend drives the resulting work in its own
execution environment.

## Language

### Routes

**Route**

The declared computation and dependencies for one instruction kind.

**Route invocation**

One execution of a route for a specific instruction from a program image.

**Stage**

An operation at a specific occurrence in a route.

**Route fragment**

A named, reusable part of a route with typed input and output. Each use
contributes its constituent stages and edges to the enclosing route.

**Payload edge**

A handoff of a value from one operation to another.

**Control edge**

A dependency on successful completion of another stage.

**Annotation**

Typed metadata attached to a stage or payload edge.

### Execution and simulation

**Program-control instruction**

An instruction authorized to select the next program position or change
whether the program is runnable.

**Retirement**

Successful completion of an instruction and commitment of its program
position or control-flow outcome.

**Task**

An independently schedulable unit of execution. A playback stream is a
task that drives successive instruction invocations.

**Device event**

A timestamped occurrence produced by a device model. Delivery can update
device state or supply input to a waiting task.

**Virtual tick**

A position on the simulated timeline used to order actions and express
deadlines.
