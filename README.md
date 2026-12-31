<!-- SPDX-FileCopyrightText: The rpds-pathtree authors -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# rpds-pathtree

[![Crates.io](https://img.shields.io/crates/v/rpds-pathtree.svg)](https://crates.io/crates/rpds-pathtree)
[![Docs.rs](https://docs.rs/rpds-pathtree/badge.svg)](https://docs.rs/rpds-pathtree)
[![Deps.rs](https://deps.rs/repo/github/uklotzde/rpds-pathtree/status.svg)](https://deps.rs/repo/github/uklotzde/rpds-pathtree)
[![Testing](https://github.com/uklotzde/rpds-pathtree/actions/workflows/test.yaml/badge.svg)](https://github.com/uklotzde/rpds-pathtree/actions/workflows/test.yaml)
[![License: MPL 2.0](https://img.shields.io/badge/License-MPL_2.0-brightgreen.svg)](https://opensource.org/licenses/MPL-2.0)

Immutable (persistent), path-addressable tree data structure.

Trees are cheaply clonable. With the `"sync"` feature they could also be shared between threads.

Based on the [`rpds`](https://crates.io/crates/rpds) crate.

## Feature Flags

- `"sync"`: Provides `PathTreeSync`, which uses atomic reference counting (`Arc`) and could be
  shared between threads. The default `PathTree` uses the faster, non-atomic `Rc` and is not
  affected by this feature.
- `"expensive-debug-assertions"`: Enables additional debug assertions that may severely impact the
  runtime performance.

## License

Licensed under the Mozilla Public License 2.0 (MPL-2.0) (see [MPL-2.0.txt](LICENSES/MPL-2.0.txt) or
<https://www.mozilla.org/MPL/2.0/>).

Permissions of this copyleft license are conditioned on making available source code of licensed
files and modifications of those files under the same license (or in certain cases, one of the GNU
licenses). Copyright and license notices must be preserved. Contributors provide an express grant of
patent rights. However, a larger work using the licensed work may be distributed under different
terms and without source code for files added in the larger work.

### Contribution

Any contribution intentionally submitted for inclusion in the work by you shall be licensed under
the Mozilla Public License 2.0 (MPL-2.0).

It is required to add the following header with the corresponding
[SPDX short identifier](https://spdx.dev/ids/) to the top of each file:

```rust
// SPDX-License-Identifier: MPL-2.0
```
