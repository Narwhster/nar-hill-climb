# Fail early, loud and clear

Fail fast, and follow the Zen of Python rule that errors should never pass silently. Reject bad input where it enters instead of letting it fail several steps later. Never hide a failure behind a quiet default. Every error should keep its original cause and state what broke, why it broke, and how to fix it.

At its biggest, you remove swallowed catches and quiet defaults that let broken input drift into downstream crashes or silent corruption. Failures stop at the boundary with their original cause intact. Rewording one error message or removing one quiet fallback is a sliver.
