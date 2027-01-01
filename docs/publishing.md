# Publishing to crates.io

Repository: https://github.com/klarlabs-studio/mote-rs

| Package | Rust import | Version | Role |
| --- | --- | --- | --- |
| `mote-rs-protocol` | `mote_rs_protocol` | `0.3.1` | protocol engine |
| `mote-rs` | `mote_rs` | `0.3.1` | framework |
| `klarlabs-mcp-protocol` | `mcp_protocol` | `0.3.0` | deprecated shim, re-exports `mote-rs-protocol` |
| `klarlabs-mcp` | `mcp_rs` | `0.3.0` | deprecated shim, re-exports `mote-rs` |

`mote` itself belongs to an unrelated crate, hence `mote-rs`; see
[ADR 0001](adr/0001-crate-names-mote-rs.md). All four packages restrict
publication to `crates-io`. Package contents explicitly include source, fixtures
needed by shipped examples, README files and license/provenance notices; build
caches and CI metadata are excluded.

## Order

Publication order is fixed and implemented by
[`.github/scripts/publish_crates.py`](../.github/scripts/publish_crates.py):

1. `mote-rs-protocol`
2. `mote-rs` (depends on 1)
3. `klarlabs-mcp-protocol` (depends on 1)
4. `klarlabs-mcp` (depends on 2)

The script skips a crate whose manifest version is already on crates.io. A rerun
after a partial failure therefore continues where it stopped, and later 0.3.x
releases publish only the Mote crates: the shims stay at 0.3.0 and pick up the
new version through their `"0.3"` requirement.

## Release checklist

1. On a branch, set the same version in `Cargo.toml` and
   `crates/mote-rs-protocol/Cargo.toml`, the `mote-rs-protocol` requirement in
   `Cargo.toml`, and add the changelog entry. Merge it through a pull request.
2. On the merged commit, confirm that `Required checks` is green, then locally
   (Rust 1.90 or newer for workspace packaging):

   ```sh
   python3 tests/compat_forwarding.py --check
   cargo package --locked --workspace --all-features
   python3 .github/scripts/publish_crates.py verify-tag vX.Y.Z
   python3 .github/scripts/publish_crates.py plan
   ```

   `cargo package` builds all four packages against their packaged
   dependencies without uploading anything. `plan` lists what the release will
   publish.
3. Tag exactly that merged, tested commit and push the tag:

   ```sh
   git tag -a vX.Y.Z -m "vX.Y.Z" <merged-commit>
   git push origin vX.Y.Z
   ```

   The `Release` workflow verifies the tag, packages all crates, reruns the
   complete acceptance gate against the pinned Go reference, publishes in the
   order above with the `CRATES_IO_TOKEN` repository secret, and creates the
   GitHub source release with checksums.
4. Verify each published crate: version and repository link on crates.io, the
   docs.rs build, and a fresh consumer build. For the shims, also check that a
   new project with `klarlabs-mcp = "0.3"` and `use mcp_rs::…` still builds.

Publication is not implied by this document or by an enabled workflow. Registry
versions are authoritative. No acceptance or CI command uploads crates.

## Recovery

Publishing several crates is not atomic. If the workflow fails part-way, check
what reached crates.io (`publish_crates.py plan`) before doing anything else. Do
not bump versions to hide a failed upload, and never yank as a recovery step:
published versions cannot be overwritten, and yanking needs the owner's
decision. Once the cause is fixed, rerun the release job; already published
crates are skipped.

## Shim lifecycle

The shims follow the lifecycle in [ADR 0001](adr/0001-crate-names-mote-rs.md):
no new shim releases for 0.3.x; at `mote-rs` 0.4.0 the shims are frozen and
their source leaves `main` (`verify-tag` refuses a 0.4 tag while a shim still
requires `"0.3"`). Neither the shims nor any old `klarlabs-mcp` version is
ever yanked.

## Trusted publishing

crates.io trusted publishing can replace the token: configure each of the four
crates for `klarlabs-studio/mote-rs`, workflow `release.yml`, then grant the
workflow `id-token: write` and exchange the OIDC token for a short-lived one.
Until that exists on every crate, the scoped `CRATES_IO_TOKEN` secret is used.
