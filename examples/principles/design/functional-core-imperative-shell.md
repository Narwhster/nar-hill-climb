# Functional core, imperative shell

Follow Gary Bernhardt's functional core, imperative shell split. Put decisions in a pure core that takes plain values and returns plain values. Put all side effects, such as files, network calls, clocks, and external tools, in a thin outer shell. You can read and test the core without mocking any external system, and the shell stays simple because it makes no decisions.

At its biggest, you split a workflow that mixes business rules with disk, network, or clock calls into a pure core and a thin shell. The core runs on plain values with zero mocks. The shell only fetches inputs, calls the core, and executes the result. Extracting one pure helper from an async function is a sliver.
