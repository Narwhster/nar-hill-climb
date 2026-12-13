# Totality

A total function returns a valid result for every input its type allows. Represent failure and absence in the return type, like Rust's `Result` and `Option`, instead of throwing, casting, or returning an unexpected `undefined`. If a function cannot handle certain inputs, exclude them from its input type. The signature alone should tell you everything the function accepts and returns.

At its biggest, you remove hidden throws, type casts, and partial assumptions across a core API or pipeline. Input types reject invalid calls, return types carry every failure, and callers no longer need blind `try/catch` blocks or defensive null checks. Converting one leaf helper from throwing to returning a `Result` is a sliver.
