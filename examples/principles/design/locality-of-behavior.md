# Locality of behavior

Follow Carson Gross's locality of behavior. Keep code that changes together in the same place, so a reader can understand one behavior by opening one file. When a single flow is split across many tiny files, one step per file, readers have to stitch it back together in their heads.

At its biggest, you merge a behavior split across single-use files for its types, helpers, and handler into one file. The whole flow then reads top to bottom in one place. Inlining one small helper function is a sliver.
