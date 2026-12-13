# Boring, direct code

Follow KISS and Rich Hickey's "simple over easy." A new reader should understand a file in one pass, with no hidden behavior. Pass data as plain values from step to step instead of mutating outer variables or shared state from callbacks. Use clear names instead of comments to explain what code does. Treat cleverness as a cost.

At its biggest, you replace indirect control flow with straight-line code. Event listeners, shared mutable state, and hidden hooks become plain steps where each step uses the last step's return value. Rewriting one clever expression or renaming a few variables is a sliver.
