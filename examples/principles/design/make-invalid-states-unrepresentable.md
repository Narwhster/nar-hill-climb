# Make invalid states unrepresentable

Follow Yaron Minsky's rule and Ousterhout's "define errors out of existence" at the type level. Design data structures so invalid combinations cannot be constructed. A bag of booleans like `isLoading`, `hasFailed`, and `isDone` allows contradictory states, while a union of named states only allows valid ones. When you keep writing guards for the same error case, change the type so that case cannot exist.

At its biggest, you replace a core record full of nullable fields and status flags with a discriminated union where each variant holds only its own data. You then delete the runtime guards and unreachable branches across its callers. Tightening one optional field on a local type is a sliver.
