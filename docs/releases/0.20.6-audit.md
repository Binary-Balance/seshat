# 0.20.6 release notice audit

Captured 2026-12-22. Native audit complete; local install and publication checks remain.

Build source [568d82eed9b8c8b54ba317b4f6c4327cb4e51a9e](https://github.com/Binary-Balance/seshat/commit/568d82eed9b8c8b54ba317b4f6c4327cb4e51a9e), ref `refs/pull/456/merge`.

Reviewed head [c1d1edb8a757c1692575bf7dde879ab15f34dfd3](https://github.com/Binary-Balance/seshat/commit/c1d1edb8a757c1692575bf7dde879ab15f34dfd3), [pull request](https://github.com/Binary-Balance/seshat/pull/456).

| source directory | Git tree |
| --- | --- |
| `crates` | `97df16338daa90ccbf66169fe872d105d38e4fbc` |
| `packages` | `7306f035fa773f479834acccfb0a5134d127f168` |
| `packaging` | `0643b033cac2800d7aff365f1cf4dd2014bc92b2` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [50965831743](https://github.com/Binary-Balance/seshat/actions/runs/50965831743), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,271,724 | `7fdd5dd382e3d30a4ee84aa6c6112b5bb8fc3498302f2acc65374e12591cf6b6` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [50965831840](https://github.com/Binary-Balance/seshat/actions/runs/50965831840), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,201,483 | `a8fded49f9e9012d2b4e047b46d09530d1800a60b019d4fbd83897992c47bfc0` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [50965831793](https://github.com/Binary-Balance/seshat/actions/runs/50965831793), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,204,587 | `79cb285bc2d331ab3fc093e9978be03c654b59f6388c7239e9f5377a5a4ccb8d` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [50965831793](https://github.com/Binary-Balance/seshat/actions/runs/50965831793), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,171,380 | `62a516c57215b0c19c7a4a8f9fa3adb90696b5a8281e821b73a3b31250b17417` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [50965831806](https://github.com/Binary-Balance/seshat/actions/runs/50965831806), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,238,780 | `cde0ce84b7c295251650161a0dcbd18fddb410b3132b4ae7fad60d02c6f56e39` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [50965832001](https://github.com/Binary-Balance/seshat/actions/runs/50965832001), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,326,801 | `88a4117b0eaf294fd906723c2aa8950d3ec3a6d004cec4f8812cba339043c349` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [50965832001](https://github.com/Binary-Balance/seshat/actions/runs/50965832001), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,250,991 | `979bcb6a42fe3b5718ac190de1a13103864310fcafaad60e05e2a20a466fc422` |
| `@binary-balance/seshat` | `universal` | [50965831743](https://github.com/Binary-Balance/seshat/actions/runs/50965831743), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,952 | `df8b084d6b7d9e8374c30fc53d2498fb9e15277bd6035d8035aa54e41a4f7ca0` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `37f73f1fdab02c456f4efee98778ba61ee8429b8318c55dd04d4900ca5c75c79` | `0644` |
| `package/README.md` | 9,621 | `90582406983b88d13de9cc2b3c7ddc1d245b84a2e989091c72a7c0a298725436` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,798,208 bytes, `9304ae7147c73d13272c85af6010f05bee3417eb2c384e956e24ee7306a34960`, `0755` | 9,971 bytes, `24875846c54429c990e52d01291b6b4140eb746a0fff75cb5b885f859f0fb503` | 498 bytes, `9825d4744550adbf29ca688ce47193a83bc6ccff6c080f1a9736422488ae4294` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,487,072 bytes, `cbb75f4aed48bf7c027962e8d2302d91e919f0fdc5a76f24c64349f6e09e6ebb`, `0755` | 9,446 bytes, `595f9abf85b16a0886e83cd21e02d5f640f4435e3866309a36a733c86e25f726` | 504 bytes, `e26da6754d29027a697b7fa5d7fbed20ec436de5ed318654be687ac82e18e84c` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,599,960 bytes, `18c4cefd3c917edb51110f459f73c2beea6c2b971e9c00c25250a32c56b27a77`, `0755` | 9,386 bytes, `597ba1c9e25cfad653135b57101e90388dd97717f26fd6a58a1e87da46e18060` | 472 bytes, `a8ec6025f7ecda30647ea6981cb11fbc5672b1f1415db5173df549dc7f240887` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,495,376 bytes, `43a260fa7be6eff2f3e617805fa03f8bf1f3f56dd828c248dafc923659a152f1`, `0755` | 9,390 bytes, `67abc2cdc6f985d12b5fd411bec0cf803a43519c79b09138187fedc2ccfea7cd` | 478 bytes, `2947d848ddd8b7690fa652f9217b09405f75a5502f27c411aa40d388ff3dcac4` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,945,536 bytes, `1546360ca668ade810e4226aa6378f30b4571c91ab6ae6e437de7c39abaa182f`, `0644` | 10,281 bytes, `f6167709bbf6c6a4d942c8a5c449bb1b759c22fe24c54f0bcfc1b5fc01b40f11` | 473 bytes, `b006615a01ff671ce995f9baa722d45371f5dc20de75de5e20b8ae174c843bc6` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,872,056 bytes, `ce135522ea66c32c6c1c79d9028a113b4fbfac37308f589f2e0107e2c936c78c`, `0755` | 14,517 bytes, `8e23c3f8b39d4906f04b4fec970aef2c721c5e68a56193b9997a36e6c01e6c89` | 507 bytes, `6ad668b91037543f663379db1af52c21953ecdaaa40247e36e5727406b7f8c09` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,560,216 bytes, `57d2b5de4e1b2f64c0d3c05a2f8500717f29637d63ba69016cf4587d6ea1307c`, `0755` | 14,519 bytes, `076f5e92001467bddaad7fea8f03a797e35d22a7d7a12f2311141f928ebbe090` | 513 bytes, `00d158efc97e9bcc2e0881b3af25c62449cc5cba05f4c9562f7864ee1caa871f` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.5`.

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

[Run 50965831803](https://github.com/Binary-Balance/seshat/actions/runs/50965831803) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
