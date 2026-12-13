# Easy to delete

Follow Tef's advice to write code that is easy to delete, not easy to extend. Well-isolated code comes out cleanly when you delete it and the one call site that uses it. Code built for hypothetical future extensions is usually the hardest to remove. You can see how coupled a feature is by what breaks when you delete it.

At its biggest, you pull a feature out of shared types, core branches, and utility files and put it behind one entry point. Deleting its folder and one call site leaves the rest of the codebase compiling. Moving one feature check out of a shared helper is a sliver.
