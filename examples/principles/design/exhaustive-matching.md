# Exhaustive matching

Model choices as closed sum types, as in ML and Rust. Every place that branches on a union should handle every case explicitly, with no catch-all `default` swallowing unexpected values. Adding a new variant should break the build everywhere that does not handle it yet.

At its biggest, you turn an open string or loose tag into a closed union across the codebase. Scattered `if` chains and fallback branches become exhaustive matches at every branch site. Dropping a redundant `default` from one `switch` is a sliver.
