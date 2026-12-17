# 0.20.4 release notice audit

Captured 2026-12-15. Native audit complete; local install and publication checks remain.

Build source [a74bf7a40b6dd3dd5b922de4f0ae2defbb262f89](https://github.com/Binary-Balance/seshat/commit/a74bf7a40b6dd3dd5b922de4f0ae2defbb262f89), ref `refs/pull/431/merge`.

Reviewed head [d089e0a92a7824ad8d00e30932b19028cb4e99a8](https://github.com/Binary-Balance/seshat/commit/d089e0a92a7824ad8d00e30932b19028cb4e99a8), [pull request](https://github.com/Binary-Balance/seshat/pull/431).

| source directory | Git tree |
| --- | --- |
| `crates` | `df22e325898f685e81300f24811c77acf214e0e2` |
| `packages` | `7306f035fa773f479834acccfb0a5134d127f168` |
| `packaging` | `54538b2707c618f863c2695623c280bb86bdf494` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [49442319880](https://github.com/Binary-Balance/seshat/actions/runs/49442319880), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,267,470 | `8fc012581d287df25af71e7ac75a0776e3d5a9a705ba530196f0e2428ae55f82` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [49442319841](https://github.com/Binary-Balance/seshat/actions/runs/49442319841), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,195,994 | `0878edbf8f2c3e99e88c42d6b78ae1eac79c67f3e66053da67ef2a7eaae8927f` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [49442319997](https://github.com/Binary-Balance/seshat/actions/runs/49442319997), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,199,199 | `42a54c3642394bf2c7a0c89dcc9ec6b89dabd84ee65a6b8ccca290ebf8b89b08` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [49442319997](https://github.com/Binary-Balance/seshat/actions/runs/49442319997), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,164,653 | `26b41b12b5060893e86c995f84483827e72e42a4a72b21010e5a36e504367dea` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [49442319783](https://github.com/Binary-Balance/seshat/actions/runs/49442319783), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,232,793 | `92a16f5bbbc8b6bd6eaef811ab39900348fad820fbe62d393b193a92205774a7` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [49442319981](https://github.com/Binary-Balance/seshat/actions/runs/49442319981), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,324,106 | `3c05720a938e4778cbcce7a4ff12f81b748086979ec419aba3d037e5fd9fe9a8` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [49442319981](https://github.com/Binary-Balance/seshat/actions/runs/49442319981), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,248,071 | `73c493df7096190683e51dd5d091a9c8d4b09c404b6423b4181cde849c77e529` |
| `@binary-balance/seshat` | `universal` | [49442319880](https://github.com/Binary-Balance/seshat/actions/runs/49442319880), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,952 | `3d61105b6029aae601b2b6eb97b3d937baa2baf687ed7ed17fe28f294d179039` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `46ecd7c46621943717a3f79c319e0a759a991a9a5c532fc520196c9ccce510e9` | `0644` |
| `package/README.md` | 9,621 | `90582406983b88d13de9cc2b3c7ddc1d245b84a2e989091c72a7c0a298725436` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,789,304 bytes, `9adbd02a639dbfd13f24dc9c778f3f3e117fc18ad3d93801c78f85eb41e584fd`, `0755` | 9,971 bytes, `84cd00fb2236932fa6b3cc5611c6c5efc414eaf978dda1659335767f99155d22` | 498 bytes, `2ee6b9bc57afe3540926eedd83043fd29ce9410013504de2df77b41b152b4de6` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,478,880 bytes, `5c6a66f1ea0da8b75f83cbb5165afe25619058b77ec10e54e979ad7fb8676cbc`, `0755` | 9,446 bytes, `8cef1842b801be0a5acff5d02338bab12480b815982b04a9a55bcdcec7f22a70` | 504 bytes, `a4d6786a96f2a00449267ed98a6bc83ecd06ec3544ea2e673188ad29bd1f1b2a` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,586,920 bytes, `4c94174003e64c549a03dc1aa8ad6fb8764972704c76ff96da05618c1f1d36a0`, `0755` | 9,386 bytes, `b9b34dd1e97e81e3fa0eed6cd9f030df195a837b102dc70f93ac2436e3878091` | 472 bytes, `0214cdff0bd7654425184dec4f8e7c91cec10ab483826d8f3ba842a7f1e72c06` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,495,296 bytes, `086f21e0814c60b77114509d3e7b9cb561625377f98c98cfe34c7ea36890cf4d`, `0755` | 9,390 bytes, `e5ad5351fac30e61dce58133e2d3cd045894b9fae55cd6216302109353982a85` | 478 bytes, `3efd208c54e1237182f876a3cefb96bf07310cd67a90ec72b3e029fe16bf8ba2` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,933,760 bytes, `686681d6d2ec7746591a6ffe703e9b5cf9e7f2a5f5af541075038a4ba00890c7`, `0644` | 10,281 bytes, `dc27d05c3b0245e41b8bf914c00033639069983bb62551c743f4b1e51dd7a869` | 473 bytes, `2c8be3e2fe673314a95caf6d20acc860cd516dc3c2febca50cc2face6288a434` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,863,864 bytes, `e882e446660f9cc44b86b8fdd478f0c5f9278b2255b0f35102d4d8e54f10f905`, `0755` | 14,517 bytes, `f5acc24e2e3aa03ecc8915a57e43e05f2505a72e439a5f8467eccc1129bfd63f` | 507 bytes, `cd3b13f5b2ef7917197ce111f21f7e6fc09d35c0b372fe344518570c669b0fa0` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,560,216 bytes, `7580a446a64d8d42affd89efb4257ef212c2f4ec28bf23053f423452bdbcf1d3`, `0755` | 14,519 bytes, `a9239b8f2f2e28db871eccaab4743190455c037835bf064db607287335567e55` | 513 bytes, `046949bbf4783cdcf48237ffb4cb49b404eae79e2e225d66af257e178575e521` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.3`.

| check | matches previous release |
| --- | --- |
| Dependency inventory | true |
| Runtime notice assets | true |
| Rust toolchain | true |

Notice bytes and SHA-256 match the previous release.

| item | added | removed | changed |
| --- | ---: | ---: | ---: |
| Dependencies | 0 | 0 | 0 |
| Runtime notice assets | 0 | 0 | 0 |

Rust toolchain: `rustc 1.98.1 (48a229cea 2026-09-01)` → `rustc 1.98.1 (48a229cea 2026-09-01)`.

## Windows runtime

[Run 49442319935](https://github.com/Binary-Balance/seshat/actions/runs/49442319935) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
