# Single source of truth

Follow DRY as Hunt and Thomas meant it, where every piece of knowledge has one authoritative definition. Define a rule, default, or fact once, and have every consumer read or derive from it. When two places store the same fact, one of them drifts. Consumers should never patch a weak definition with local fallbacks.

At its biggest, you merge a rule, schema, or state calculation maintained separately across types, validation, and consumers into one definition. Everything else derives from it, and you delete the parallel copies and local fallbacks. Extracting one repeated string or number into a shared constant is a sliver.
