# Parse, don't validate

Follow Alexis King's rule. Parse untrusted input once where it enters and turn it into a type that only holds valid values. Downstream code trusts that type and never checks the input again. A validator that returns a boolean and leaves the value loosely typed does only half the job.

At its biggest, you parse raw boundary inputs like JSON, CLI args, or env vars into domain types once at entry. Those types flow through the whole pipeline, so you can delete the repeated checks, re-parses, and defensive error paths downstream. Moving one guard check a function earlier is a sliver.
