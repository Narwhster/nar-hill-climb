# Ports and adapters

Follow Alistair Cockburn's hexagonal architecture. Put each external tool behind a small port written in your domain's terms, and keep all tool-specific code inside its adapter. The adapter handles the tool's API, cleans up after it, and translates its failures into domain errors. Swapping the tool should only require writing a new adapter.

At its biggest, you move an external tool's SDK imports, wire types, and error handling out of domain modules and behind one domain-shaped port. Core code no longer imports that tool at all. Wrapping one vendor call in a helper while other files still import the SDK is a sliver.
