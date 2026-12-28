# Parking between runtime calls

Message preparation (`ReusableMessageRecipe::prepare` and
`BuildMessage::build_message`), instruction execution (`Execute::execute`),
and effect handling (`Apply::apply` and `HandleEffect::handle_effect`) each
run synchronously to completion. A driver may park a route only after one
of these calls returns. The boundary is one call, so the driver can park
between handlers even when they belong to the same instruction.

This keeps the suspension point visible to the driver. It can retain the
returned value and the next operation without keeping a partially executed
handler or its temporary borrows alive.

For example, a device can start work and return a `WorkHandle` as its
effect. The route can declare a wait with `await_work()` before passing
the result to another handler. If a handler needs to wait halfway through
its work, split it into two calls and pass the state needed to resume
through the first call's output.
