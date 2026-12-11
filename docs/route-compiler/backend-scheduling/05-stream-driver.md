# Integrate binding modes into the stream driver

**Implementation branch:** `work/route-compiler-stream-driver`, after the simulator interleaving tests. Exercise the same public dispatch surface under the simulated and Tokio playback backends.

## One instruction per step

Prepare the checked fetch, occurrence-specific admission requirement, and composed callable before waiting. Instruction admission may borrow the backend context but must release its borrow of the machine and instruction before the stream parks. After admission, record `Issued` and give the invocation its machine borrow. Record `Deferred` only on the first pending poll, retain that pinned invocation, and retire only on success. Preserve the existing retirement value and halt/fault behavior for stream callers.

Instruction admission and annotation admission happen at different times. An inbox can gate a receive **before issue**. An annotated stage inside the selected route can delay **after issue**, even when its device operation is synchronous. Only the latter wait can produce an instruction deferral after successful stream admission. Keep observed events, cancellation, and PC behavior consistent with that order.

Use the mixed async step for a stream that can wait at either level. It can retire a ready invocation in its issuing turn and use the executor's real waker when an invocation suspends. A fully synchronous route set establishes synchronous **lookup**; by itself it says nothing about whether stream admission can park. Keep the existing async step contract. A future synchronous stream-step API would also need a static guarantee for admission and is outside this revision.

## Acceptance

Run playback under both backends with immediate issue, pre-issue waiting, first-poll deferral, resume, halt, fault, and cancellation. Check instruction count, issue/retirement order, tick/causal records where applicable and device-visible outcomes. A synchronous `Step` adapter can directly invoke a proven synchronous route. Remove single-poll assumptions from those migrated adapters. A deliberate first-poll assertion remains appropriate in fixtures specifically measuring ready dispatch. Compare stream layouts and allocations after moving PR 4's lookup into the driver; a second wrapping future or retained set borrow can reintroduce cost here.
