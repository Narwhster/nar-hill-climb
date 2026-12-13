# Deep modules

Ousterhout's deep module hides a lot of complexity behind a small interface. This matches Parnas's information hiding and "tell, don't ask." Callers ask a module to do work instead of reading its internals and doing the work themselves. Pull unavoidable complexity down into the module that owns it, rather than pushing it onto callers. Avoid thin wrappers that only forward calls.

At its biggest, callers stop running several internal steps in order and make one call instead. You delete the wrappers and glue code around those steps. Inlining one pass-through wrapper is a sliver.
