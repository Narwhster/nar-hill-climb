# Right-sized abstraction

Follow Sandi Metz's rule that duplication is far cheaper than the wrong abstraction. Merge code only when two places represent the same concept, not when they happen to look similar. If a shared helper needs a different flag for each caller, it is the wrong abstraction. Single source of truth is about knowledge, while this principle is about code shape, so the two do not conflict.

At its biggest, you break apart a shared abstraction full of caller-specific modes, callbacks, and special cases. Each caller gets its own plain code, and you delete the option flags that held the shared version together. Removing one boolean flag from a small helper is a sliver.
