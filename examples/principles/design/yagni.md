# YAGNI

Follow Extreme Programming's "you aren't gonna need it." Build for what is used today, not for imagined future requirements. Skip extension points nobody uses, options nobody sets, and defensive checks for states already ruled out earlier. Keep only code that is needed now.

At its biggest, you replace an entire speculative layer with plain code for today's callers. Examples include a plugin registry with one plugin, a strategy hierarchy with one implementation, or config options nobody sets. Deleting one unused parameter or dead helper is a sliver.
