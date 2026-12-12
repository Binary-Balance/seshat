# 0.20.2 release notice audit

Captured 2026-12-10. Native audit complete; local install and publication checks remain.

Build source [6fa4051315f2fc758712dbe8a7d67a7592d8a0b6](https://github.com/Binary-Balance/seshat/commit/6fa4051315f2fc758712dbe8a7d67a7592d8a0b6), ref `refs/pull/391/merge`.

Reviewed head [03668a1f2c20e376997dcf3f504e0d21b404de80](https://github.com/Binary-Balance/seshat/commit/03668a1f2c20e376997dcf3f504e0d21b404de80), [pull request](https://github.com/Binary-Balance/seshat/pull/391).

| source directory | Git tree |
| --- | --- |
| `crates` | `9206c81b01051ec99badc2bd12de6fd1581a0312` |
| `packages` | `9c2898a64617315f36cb8e74a225917a635e5364` |
| `packaging` | `d68c339d262e5bf225feec74b20da1c4116218fe` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [48573604734](https://github.com/Binary-Balance/seshat/actions/runs/48573604734), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,266,667 | `3f21fc23dc6b00a37fddfaef585b7c175d6acf35915b3f9713dc681807a90b4c` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [48573606730](https://github.com/Binary-Balance/seshat/actions/runs/48573606730), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,194,077 | `bda5b56c7b108cb7948fc60d28690ace58e75ffb76492edb16ceefff19515cb3` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [48573604719](https://github.com/Binary-Balance/seshat/actions/runs/48573604719), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,197,282 | `f996d1b9b362fbd1b000afe6575289f1cab2b4d7c8c3f7a0992fcad3237c79ac` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [48573604719](https://github.com/Binary-Balance/seshat/actions/runs/48573604719), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,163,317 | `327630aea444b01adee8e92f7ec043e21e2d9c58c5699f781200166773bbf490` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [48573605049](https://github.com/Binary-Balance/seshat/actions/runs/48573605049), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,231,482 | `b6c2d59d926706173215cd6247c1fa9a328f7d7c2a76e8053a4c6b449ccb2abe` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [48573604787](https://github.com/Binary-Balance/seshat/actions/runs/48573604787), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,322,677 | `00d3eb917daa43f77f0fa8896a66be3900c97d9766c2a1f0868a79a1e8daa683` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [48573604787](https://github.com/Binary-Balance/seshat/actions/runs/48573604787), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,245,561 | `d741db57622077d270a8b201df6ffeea0251d4d0c5cc27ae62f7714f5266ebea` |
| `@binary-balance/seshat` | `universal` | [48573604734](https://github.com/Binary-Balance/seshat/actions/runs/48573604734), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,913 | `fe801f4fdb5998509ddbb75ad9fc77c31137e8f505ed325556aa41a908acbf9e` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `0894f2bf40ff0c9a92d2714c585e7f41dd1bdf8da0b58f4fb1aae407447f6898` | `0644` |
| `package/README.md` | 9,442 | `9dfcdb4922630e0144176afc6065b02eda39d02c22d4b1b980e8aa5e7c22bf72` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,786,656 bytes, `c7025f22039999d1fbe4ed719b6c4fba8f280a3bc79896b4a15498e03bde805d`, `0755` | 9,971 bytes, `cbefe382942ff344be3deb6ef04a5febc4c58b0ef39a1e0e505c9805b6a2b454` | 498 bytes, `944fd16ef30d50bf298e4f2e91483c94ff1891e0d8fb128d37758e0de783a39e` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,478,880 bytes, `3944bf2d110bbdbd22e078b21c3d7da3238791d57d57335acf34272de7b786f6`, `0755` | 9,446 bytes, `57a5828c6a58f1a98087d7235f1a9b6881f5a8dd671ddce0caaf496128a54d1f` | 504 bytes, `0e29322b85ff8c30ec4ca210888aa1f9bb23a6da6126593b6039a2339f6288fb` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,582,896 bytes, `45da17718648748ab37e0b1d2ba567f903179f4e8e0ce980edd6844ee82d7b53`, `0755` | 9,386 bytes, `85e6e14b71ee848c1480f66b905a378080cbdf509ea7c5074cfcd6f8edb6bd55` | 472 bytes, `9db09c154431940a1641424a7894e9144fdf5b82084481fad4f73a8872ba6d1c` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,478,720 bytes, `f809ab2465a99653c81c7dc389d1732022aa310329f2e07615d4c0cf08b517a7`, `0755` | 9,390 bytes, `9c0919e82e6a0776a186935970f6ee99e829404a893bef2652e6308536934d32` | 478 bytes, `98ca5d786efb8c95102b4555aecf26c6b5f512e42e4e3b86baba1f30a050917c` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,930,176 bytes, `41b1e67e39ea5e172ba70fcff73c8f0eea831abe48233721be24fa6fd7c4fb8f`, `0644` | 10,281 bytes, `5d900b49c56034cbcd5f017c56109b5a1206d16d664e2f201883222755c34c21` | 473 bytes, `674f6795cb971f1292a17ae3599bfa61d77207fa625cdd6cdb5893c0da9f8672` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,859,768 bytes, `0afb21f71330fe8f98080be82f12eca4191c54a6c27065c1c8f02b53506cd0da`, `0755` | 14,517 bytes, `ed29e6850d96dee054f14f2d0ba454c9a0a5dedddd14fd66c249718a5ff721f9` | 507 bytes, `8dece896cdf02b183425ddbd388bf378d4ee11ec7c5979954b7282e04acff081` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,494,680 bytes, `5409d72751ae4114c2b46b8ce50a807a10ca4d8fa4eace8b7d0dea2aec98de4c`, `0755` | 14,519 bytes, `a01431e1187d9b54366f873b124d84d550b856503be7ae7ab579a304df648d31` | 513 bytes, `c6e9e52ff6b2ee2e6482b0bc76fd489aeefff791ffe4dc0ee673a2dab8f43697` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.1`.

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

[Run 48573604858](https://github.com/Binary-Balance/seshat/actions/runs/48573604858) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
