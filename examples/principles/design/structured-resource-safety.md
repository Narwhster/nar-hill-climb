# Structured resource safety

Close every resource in the same scope where you open it, following RAII and structured concurrency. Errors, early returns, and cancellation should release the resource automatically without relying on callers to remember. A reader should see a resource's full lifetime in one place, not spread across callers.

At its biggest, you move subprocesses, connections, temp files, or background tasks from manual caller teardown into scoped ownership. Every error, early exit, and cancellation then releases them automatically. Adding a `finally` block inside one function is a sliver.
