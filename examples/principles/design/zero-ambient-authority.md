# Zero ambient authority

Follow the capability-based security rule. Code can only use what its caller passes in, and those dependencies appear in its signature. Functions never reach out on their own for globals, the clock, randomness, environment variables, or the filesystem. A signature shows everything the code can affect, and tests can pass in fakes directly.

At its biggest, you remove hidden access to env vars, singletons, the clock, the filesystem, or the network across a whole subsystem. Those dependencies enter explicitly at the top, so tests pass fakes directly instead of monkey-patching globals. Passing the clock into one leaf helper is a sliver.
