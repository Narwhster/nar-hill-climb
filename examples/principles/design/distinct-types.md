# Distinct types

Avoid what Fowler calls primitive obsession. Give different concepts different types, even when both are strings or numbers at runtime. A file path, an ID, and a label are not interchangeable just because they are all strings. When the type carries the meaning, swapping two values fails to compile and callers do not need comments to tell them apart.

At its biggest, you give distinct types to core values that cross modules as raw strings or numbers. Those types flow through the whole call chain, so swapping them anywhere fails to compile. Branding one parameter on a single helper is a sliver.
