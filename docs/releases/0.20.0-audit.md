# 0.20.0 release notice audit

Captured 2026-11-30. Native audit complete; local install and publication checks remain.

Build source [e7fd968c93c47469fdd4f69e7b8a07f7c2f128cf](https://github.com/Binary-Balance/seshat/commit/e7fd968c93c47469fdd4f69e7b8a07f7c2f128cf), ref `refs/pull/318/merge`.

Reviewed head [b9066e16b125b3c196344427f1364c3acb893256](https://github.com/Binary-Balance/seshat/commit/b9066e16b125b3c196344427f1364c3acb893256), [pull request](https://github.com/Binary-Balance/seshat/pull/318).

| source directory | Git tree |
| --- | --- |
| `crates` | `586bbdf9e9287cb347c5a15f5469fa2a076d9c33` |
| `packages` | `5ad3915e1bd1fa2d5d903328fcad342451c166a3` |
| `packaging` | `65aa69f1a323cc8370fa2db58678d35b87c01430` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [46358219443](https://github.com/Binary-Balance/seshat/actions/runs/46358219443), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,223,437 | `3c9a07c65be340bcf15e49d262e1662163bb9dd37718d24616d91d84edb5e06b` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [46358219495](https://github.com/Binary-Balance/seshat/actions/runs/46358219495), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,151,758 | `b95811e3fdb3520eceaa7eb3b8dbc21f211394e6b2f41e520b0e9a33145caf8a` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [46358219547](https://github.com/Binary-Balance/seshat/actions/runs/46358219547), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,156,156 | `e7c037034ba778abb211f8f758896e50f596a5debb4d4e6222313df69de70110` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [46358219547](https://github.com/Binary-Balance/seshat/actions/runs/46358219547), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,117,556 | `bd501f37a49db524e824d8e0521a8c3d8a7d07acaffa33e1fde6c9d8fd15a559` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [46358219676](https://github.com/Binary-Balance/seshat/actions/runs/46358219676), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,185,855 | `9ded43bd10b48244404c04a575188bf3b9ea228c1ff8ffbf9ed74747c64e1793` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [46358219553](https://github.com/Binary-Balance/seshat/actions/runs/46358219553), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,278,541 | `a51e651bf9fea6f6c45ca075a66147c22b5250009543a46f6f01a97281ba791c` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [46358219553](https://github.com/Binary-Balance/seshat/actions/runs/46358219553), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,199,013 | `5a1193904ac9aa4cdee26705c53687308ef1097c56514f3ef4c8de59b1bc7e41` |
| `@binary-balance/seshat` | `universal` | [46358219443](https://github.com/Binary-Balance/seshat/actions/runs/46358219443), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,841 | `3c3d79fad286d6508427d240d00407b934c30597d5ad01caa3ca8f1fbd1f07e9` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 5,741 | `d2a75ed6cd7055125f153a8c3eab769ff2f220c171e6d7105fe226e58530f84e` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `2fce7512e29ca74ca86542a1729cc8d775223af6e87c46ab19dce00b1f62e12d` | `0644` |
| `package/README.md` | 9,423 | `f515a0a5c59da18984fd2799651692788007bdc82a08da8324df02add25bcbfd` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,683,616 bytes, `21e0e7f356f4ce9a6c00ce715c139dabd04da74b71fef253c170492a114f3672`, `0755` | 9,971 bytes, `39881544cc543547f0659cbd44a832c407c6d90f26b6f800afc0d2c0fdd5ecb0` | 498 bytes, `44fdcf7c452b937a7f5ce40b535ee78faab9813aaab8ce636b348cf79d4c1a7b` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `linux-arm64` | `package/bin/seshat`, 2,384,592 bytes, `1afe0b88803be5cb735bf45ffcbf7821bbd826a1b2a5061bdb1636d11c8dc161`, `0755` | 9,446 bytes, `a6f253ff5a2392c179207c87174c9b88f8e90e4a49ebee23573c9ee23a1feddd` | 504 bytes, `6cef5753a0a2025fe728a10eebe499733021460ec0993866b9fbbbbfe01d013c` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `darwin-x64` | `package/bin/seshat`, 2,480,480 bytes, `990b94835800fda8fa6ac8899edf345d01b367a010c819b733c26102726a0169`, `0755` | 9,386 bytes, `0ea3364eb4a54a940fbfc87afe1eb5a5b433b60b78e3952b955635565f3bc07a` | 472 bytes, `e19270e1160d12f429041548bd323512093e877ecd798170497bbe7c4597a38b` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `darwin-arm64` | `package/bin/seshat`, 2,375,296 bytes, `0fba9c4b9ec390ab3f16a0496f6557574fcc3edbb97c2d6b28689a71ac6747fa`, `0755` | 9,390 bytes, `5dc65ca7cc0b82e42f82735f26deff662535dbdbd063ba1670bb9429c3bd3615` | 478 bytes, `d91da0091c0b016913598fdd357b3f02113f9f79f483568b0db361eb26339938` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `win32-x64` | `package/bin/seshat.exe`, 2,826,752 bytes, `cf4bee056d2f73cd85aefda40ea3ae59ed7359ee16e1166a6757bda37195ced6`, `0644` | 10,281 bytes, `fdbe3b04c9eca4a33ecc25d9c1001422ef33f4552d1d7abd47f616572eadbddf` | 473 bytes, `85b2a5ff0270480656e9c485564bef16c245420051a8c66c4dfe5fe7d3ecd508` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `linux-x64-musl` | `package/bin/seshat`, 2,753,208 bytes, `359cb7a1b776a1e884560745a2af23de11490e3914b45c882ac87ea3675cc2f2`, `0755` | 14,517 bytes, `8f32258660ee5a59e8dc3a4a6d044e02c94a1d8d4da88effa087fa65f078dc2d` | 507 bytes, `285484111c66a9742099cb8aa5a9074d76ad87d5bc2187bf604be517e275d223` | 2,103,056 bytes, `d8b1e857007b65345ac5690310188b6112bde332b81b1faf11c204d645aef927` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,429,064 bytes, `6b08bf0dcdcebb0878f03701d14c6e5d53de2f68156acf545d44a043da1898cd`, `0755` | 14,519 bytes, `3365880a1f39f54de91c9cd56fc647222a3a9193d2317f8d1cf7b0de4a01384b` | 513 bytes, `96a8f002318fc25dc27d5ea1593ccd478385afe3dee267ffcc033e423d168934` | 2,103,056 bytes, `d8b1e857007b65345ac5690310188b6112bde332b81b1faf11c204d645aef927` |

## Previous release comparison

Previous version `0.19.0`.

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

[Run 46358219452](https://github.com/Binary-Balance/seshat/actions/runs/46358219452) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
