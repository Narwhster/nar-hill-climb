# One-way dependencies

Follow the dependency rule from clean architecture. Dependencies point in one direction, from the outer layers inward toward the core. Core modules never import outer layers, and modules never form import cycles. You should be able to understand any layer by reading it and the layers below it, without looking above it.

At its biggest, you stop core logic from importing outer layers like HTTP, CLI, UI, or storage, or you break a cycle spanning multiple layers. Afterward, the core compiles on its own. Moving one shared type to break a cycle between two adjacent files is a sliver.
