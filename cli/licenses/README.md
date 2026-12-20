# Key Chat distribution licenses

[The packaging script](../../scripts/package-cli) calls
[the license generator](../../scripts/cli_licenses.py) for every alpha
and stable build. The npm package and the direct binary release directory
both carry the following materials.

| File | Origin |
| --- | --- |
| `LICENSE` | The project's Apache-2.0 text, also checked against the pinned provider |
| `THIRD_PARTY_NOTICES.txt` | Crate versions, license expressions, attribution, original license texts and MPL source locations with SHA-256 hashes |
| `RUST-COPYRIGHT.html` | `COPYRIGHT-library.html` from the pinned Rust toolchain |
| `MPL-SOURCES/*.crate` | The original, complete crates.io source archives for MPL components. Extract with `tar -xzf` followed by the file path. |

## Reviewing the inputs

The inventory covers the locked Linux x86_64 CLI with default features off.
It includes build dependencies and procedural macros conservatively. It
excludes development dependencies and crates selected only by other workspace
members. The CLI, core and the two provider crates are checked separately as
local Apache-2.0 packages. The signature port retains the MPAS attribution.

From the repository root, compare the current graph with the baseline.

```sh
python3 scripts/cli_licenses.py --inventory | diff -u cli/licenses/reviewed.txt -
```

Investigate every difference. Check license choices, native code and nested
notices in the actual crate archives. Check upstream for additional terms when
the published archive omits them. Review any other source or attribution
requirements before updating [the inventory](reviewed.txt) in the same change.
The check records dependency names, versions and declared licenses. It cannot
establish distribution rights by itself.

The generator reads Cargo's standard registry cache. It checks each archive
against `Cargo.lock`, collects license and notice files, and shares identical
texts by reference. It includes the nested AWS-LC notices and the Rust
bindings' licenses for bundled SQLite. This build uses SQLite, which is
[public domain](https://www.sqlite.org/copyright.html). It omits the unused
SQLCipher subtree. Revisit this choice if the database features change.

The MPL source delivery assumes unmodified registry crates. The generator
compares the extracted files with the archives. If a future release patches
an MPL component, include the actual modified sources and review the
[distribution requirements](https://www.mozilla.org/en-US/MPL/2.0/#distribution-of-executable-form)
before shipping.

## Supplemental texts

[The supplement map](supplements.json) binds missing texts to specific crate
versions and upstream commits recorded in each archive's `.cargo_vcs_info.json`.
The release build does not fetch notices from a moving branch.

- [decancer](https://github.com/null8626/decancer/blob/86c57aaf0048ca07577de9a79e488909b5001ad6/LICENSE)
  and [oauth2-reqwest](https://github.com/ramosbugs/oauth2-rs/blob/72ce74401c26eb4dc85dcbfde587bbcfc149e3ae/LICENSE-MIT)
  use the corresponding upstream MIT texts.
- The six Ruma crates use [the same MIT text](https://github.com/ruma/ruma/blob/c0ac30f8c77e1c32607f30f69646aea7a5ac38cc/LICENSE)
  at their respective upstream revisions.
- The [Matrix SDK](https://github.com/matrix-org/matrix-rust-sdk/tree/b18166c68bb958a21f0bca8b2d8320cb53583362)
  and [Matrix Pickle](https://github.com/matrix-org/matrix-pickle/tree/3eb007eae1ca87e3a3683c99a58fd19289abae52)
  use the same Apache-2.0 terms as the project.
- The eyeball and readlock crates use the MPL 2.0 text copied from the
  locked `as_variant-1.3.0` archive.

Run `python3 scripts/cli_licenses.py --verify PATH_TO_TARBALL` after packaging.
This regenerates the expected material and compares every shipped notice and
source archive byte for byte. CI also compares the offline installation with
the direct release directory.
