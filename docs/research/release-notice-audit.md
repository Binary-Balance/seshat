# 0.20.1 release notice audit

Captured 2026-12-07. Native audit complete; local install and publication checks remain.

Build source [e2cc4c182f1adde397f040dae819d988a50ceb1a](https://github.com/Binary-Balance/seshat/commit/e2cc4c182f1adde397f040dae819d988a50ceb1a), ref `refs/pull/385/merge`.

Reviewed head [8186c217291d0284c8b63bc995ca4b2abd2c2585](https://github.com/Binary-Balance/seshat/commit/8186c217291d0284c8b63bc995ca4b2abd2c2585), [pull request](https://github.com/Binary-Balance/seshat/pull/385).

| source directory | Git tree |
| --- | --- |
| `crates` | `019ea4705e9930de957c6fb837df1e00f67e3df3` |
| `packages` | `9c2898a64617315f36cb8e74a225917a635e5364` |
| `packaging` | `39febaf8579d30888c37bea1ba7271963ddece65` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [47755904704](https://github.com/Binary-Balance/seshat/actions/runs/47755904704), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,261,021 | `dd023e12db10d79ede57eb518ae5e5af69c2fe383d1296e25cb3cba064b9216c` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [47755904841](https://github.com/Binary-Balance/seshat/actions/runs/47755904841), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,189,306 | `33d0d1a8d64b2b2eceb7b39085349f346b7b8c39c3fa51ceee414cf747f36b3f` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [47755904706](https://github.com/Binary-Balance/seshat/actions/runs/47755904706), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,193,669 | `82d296c59fb371a10ead405d09af06337151376ff684b5ee45fde27a3c867508` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [47755904706](https://github.com/Binary-Balance/seshat/actions/runs/47755904706), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,159,239 | `0502d938c4b6353f6387d6c2ff197f8b03bc07b44a423f85aad544b21553113b` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [47755904686](https://github.com/Binary-Balance/seshat/actions/runs/47755904686), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,225,121 | `93f9b98504bfa2cdda70dfca26c7fd9284fa340386ada09027fa360e2a9c51e7` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [47755904827](https://github.com/Binary-Balance/seshat/actions/runs/47755904827), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,314,324 | `fed2782538429379d4c8d187dd5e840dbd57fb8a7eb4b3a9000375375b36c9d2` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [47755904827](https://github.com/Binary-Balance/seshat/actions/runs/47755904827), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,240,120 | `b89dd27aec6d666258a7dd055d9dd4daf3ff06e82e9482f2a3ee284106775ce0` |
| `@binary-balance/seshat` | `universal` | [47755904704](https://github.com/Binary-Balance/seshat/actions/runs/47755904704), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,912 | `c9feecd44188d943ca8ea7d6ac7b1e3d750694b904b2f92375b618af05e85d12` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `29f09a5598754d1b98822de1777778279fd60e6f3c363ca91383f1355a7d56f7` | `0644` |
| `package/README.md` | 9,442 | `9dfcdb4922630e0144176afc6065b02eda39d02c22d4b1b980e8aa5e7c22bf72` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,770,648 bytes, `67ced24fee16862e52e391d6132f5eb9ed823046a0e00dfceb27608515409aed`, `0755` | 9,971 bytes, `89fe6eb8574ba100718aa6142986828b0aeb5ea5fb49436e2dd37f774a0d02d8` | 498 bytes, `fc6a4106f3c6efd2560ed6df2450964fced7b518fb7a29f037777f6f021011a2` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `linux-arm64` | `package/bin/seshat`, 2,466,592 bytes, `322a0791642c869127c32ec640e7dfb060bb9b9bad21214445a2e001c05c9e0e`, `0755` | 9,446 bytes, `c2d783b4f0293958ae20268e82d670996aca6120c043dbf1bb56d116aad41c4a` | 504 bytes, `0aa58f961a1c11e9d879ab3c691452a4d9d7ef4139491e496c5b1fe25c8166ed` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `darwin-x64` | `package/bin/seshat`, 2,566,272 bytes, `30b3e220fec603acf1fd6f1690de3ec0a6d38a06d909160b2c312e69cd0891af`, `0755` | 9,386 bytes, `525572ea51eea2cf7764f0ab2a71f4c49e398e0cde7b6cb5cacec3224aea7ad4` | 472 bytes, `56de2d4001b4088dd4e71bcc6e804c28a2d79e742a11151439796c8e3bb642a7` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `darwin-arm64` | `package/bin/seshat`, 2,462,000 bytes, `18876fcc2ebef7a66cb547f6432e53db65618ee742743a10c2e8479a2f0ed468`, `0755` | 9,390 bytes, `ee1ca908cff9853a15f6c89d499b242474bb386acac7cec01d123c5015d42402` | 478 bytes, `9f4cb4f493cf50e21d5d0537f79f218cce0058a515e0ba6c0efd22e70ea454e7` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `win32-x64` | `package/bin/seshat.exe`, 2,909,184 bytes, `4df373db070413a84320034dba6fbf3db12ab10f895c76fedad1c0de1176b7eb`, `0644` | 10,281 bytes, `d45e24d30fb68bf0c58633ddc06c30819e2c411e2ad91da9d0fe03dc4164779f` | 473 bytes, `1e43a35fe16c95e285d02db128ae8bacf27599f61c00771144fd541dff856411` | 2,057,917 bytes, `890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8` |
| `linux-x64-musl` | `package/bin/seshat`, 2,843,384 bytes, `1aa0c1d93fbfbbbd743412e901f6e5499b2d790cc70bca2983b292d0ad7cedaf`, `0755` | 14,517 bytes, `912b3c6cf172bfddb0b540fa77807a435270250a701af1ddf56537f2147640a0` | 507 bytes, `0dbccfaa5d44f05f19b461f57a095790f8d5544233072081d00e9b689008623d` | 2,103,056 bytes, `d8b1e857007b65345ac5690310188b6112bde332b81b1faf11c204d645aef927` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,494,680 bytes, `f49eee2dd806e29f569b9d0899e9bec4f7619817f3641c54a773040b2f5f4440`, `0755` | 14,519 bytes, `b99a1be40959e4e0a5f70f1b0603a6977106451d2af60929f0e88ec0982fdd96` | 513 bytes, `147a64581e1b2ac5f9a6da6a5c80301a75cdec4dd5fdd7c1b747a56d7d71b1b3` | 2,103,056 bytes, `d8b1e857007b65345ac5690310188b6112bde332b81b1faf11c204d645aef927` |

## Previous release comparison

Previous version `0.20.0`.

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

[Run 47755904731](https://github.com/Binary-Balance/seshat/actions/runs/47755904731) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
