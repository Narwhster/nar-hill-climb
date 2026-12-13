# Idiomatic Effect, not performative Effect

Write Effect the way Kit Langton and Tim Smart do. Use Effect for its real guarantees: typed errors, scoped resources, `Layer`-wired dependencies, and exhaustive matching. Wrapping code in Effect only to satisfy a lint rule, or wrapping a value in `Option` only to unwrap it right away, is Effect with a JavaScript accent.

At its biggest, you rewrite imperative code that leans on `Effect.tryPromise`, `Effect.runPromise` bridges, manual `finally` blocks, and hand-passed services. The flow uses native Effect instead, with tagged errors, `Scope`, and `Layer`. Tidying one `Option` check or pipe chain is a sliver.
