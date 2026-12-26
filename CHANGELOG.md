# Changelog

## 0.2.0

Identical vectors now compare as `Equal` (they used to look like a conflict).

- Breaking: `VersionOrder` has a new `Equal` variant.
- `ConflictResolver` no longer issues the same counter value twice.
- `increment` no longer panics at `u64::MAX`; new `checked_increment`.
- Licence is MIT, matching the LICENSE file.
