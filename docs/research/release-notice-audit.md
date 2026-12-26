# 0.20.7 release notice audit

Captured 2026-12-24. Native audit complete; local install and publication checks remain.

Build source [da40f43fc1ae53e6685e568fdd43c398cb6fc518](https://github.com/Binary-Balance/seshat/commit/da40f43fc1ae53e6685e568fdd43c398cb6fc518), ref `refs/pull/460/merge`.

Reviewed head [15d3aaee48e9c7ff81c66a1d94a14d502acf0673](https://github.com/Binary-Balance/seshat/commit/15d3aaee48e9c7ff81c66a1d94a14d502acf0673), [pull request](https://github.com/Binary-Balance/seshat/pull/460).

| source directory | Git tree |
| --- | --- |
| `crates` | `ae6cbb29c204ea0944fd4a1a6899dd5629723b7e` |
| `packages` | `7306f035fa773f479834acccfb0a5134d127f168` |
| `packaging` | `d121030f6a9de866d1c79bd7ea7d187de55c7d97` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [51546410907](https://github.com/Binary-Balance/seshat/actions/runs/51546410907), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,271,781 | `dd72ed2327b4d5084760e5bca15fe38f4f21dc307c5c7f85d98ee7379d09bf5b` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [51546410902](https://github.com/Binary-Balance/seshat/actions/runs/51546410902), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,201,525 | `e195b908a69080c56a75fa7bf0d8643522e067815ae9701aa4456aca001d86bc` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [51546411056](https://github.com/Binary-Balance/seshat/actions/runs/51546411056), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,204,573 | `818aae13647a3e44b972bfc1e564ac386d618fb1730fe4d4926814a6bed080c1` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [51546411056](https://github.com/Binary-Balance/seshat/actions/runs/51546411056), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,171,361 | `cfb7a82bfe322087cfddc72ce4987f082fefb86dc32b98a00ffba852ef3b579d` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [51546411089](https://github.com/Binary-Balance/seshat/actions/runs/51546411089), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,238,824 | `b386f91f560972daa93b66f629e0405841d8527c099cdfa655906fc92a7cf6d2` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [51546410897](https://github.com/Binary-Balance/seshat/actions/runs/51546410897), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,326,731 | `6518673a61d27044abf00d803ea9425d3797d851a69503a18f85976a56481548` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [51546410897](https://github.com/Binary-Balance/seshat/actions/runs/51546410897), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,251,069 | `9b732f8eec850fd05357e7ef619c1fb5cc94fbfd423e165d999323b5fb52bf38` |
| `@binary-balance/seshat` | `universal` | [51546410907](https://github.com/Binary-Balance/seshat/actions/runs/51546410907), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,952 | `da617a1c5a9de055645c1b4c93bf8399684e8c11a976509bde5656c6e73b2f1a` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `cf03f956a21bbfffafe54d836d52e0f5ef8fab39a4eb60b08c00023d3306ee25` | `0644` |
| `package/README.md` | 9,621 | `90582406983b88d13de9cc2b3c7ddc1d245b84a2e989091c72a7c0a298725436` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,798,336 bytes, `4ac93c77bd33bb92e2f63c6af118cdad04e70d4ff4fa47e24f49f18addbe3804`, `0755` | 9,971 bytes, `de1ecdddd1b01e051d6bacbf665aca8a42f646765eb173d8d3fc24355f4f6e24` | 498 bytes, `b459392f2cae9e64bd3e42cd0087cd514c9470ba4dd581f11ab8a5089459e0cc` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,487,072 bytes, `d467d2743afbe3d9558800a18e07b45bef8e948e16a6f4abe19dfeea10aa9333`, `0755` | 9,446 bytes, `a85e64d4616a306b95434beb2b67ff2d0ca379aa069959ee5f4ea304c9599a40` | 504 bytes, `01b47cb0872aa60319d5ad5082ab39456b95e9471396fd704dfa3db5f18c9ce5` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,599,960 bytes, `495cdd9b393e7cc8bde01c1bd69716d5186fecbd46f89b081a2bb855a0d1fa50`, `0755` | 9,386 bytes, `1182498e6ee49e7b0c80733359cd0fea536bd244310099c803c2f89abe4de5c0` | 472 bytes, `fcce4c23d2b84b2857f6013b14cc883b5dc91e9ac1142277802b2241ca035358` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,495,376 bytes, `ca3efefa5e75dbdc8e942531e9f95252384c41e1efa29b2b21c5fb47ee1cd2d9`, `0755` | 9,390 bytes, `d36d744359da10d9066d2d00dd367e87c544fe9a92c2919abae879ac253d051d` | 478 bytes, `853ab9434e766895e99084e241a0dec8f7c3186c8542bc4a2f814242ef15e26a` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,945,536 bytes, `2b7ef27f364561e8f0268ea3f0f5e63527bdc8fbde67f98312d343c7874d320a`, `0644` | 10,281 bytes, `610f101081c3ed3d011a3707b1e0f9192618bce59d5093ef793a0a55447a8d83` | 473 bytes, `627399fa47b154f8ba72f9efc71f93459b664309c419449ceaa6a21869f92dd2` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,872,056 bytes, `5200c0c24836b4d8d8ba74dcab7a66031bf5697ac886d9eb5f52db721fd9921a`, `0755` | 14,517 bytes, `0d1e16d4a6744d4a29f7452c9ad9c0bbf738da96537a0d7b32ae63fcab8d97e6` | 507 bytes, `7510f37073e61312ece0a6f965d0949ba3d8fabeee4eb539325ad743d98b4ec3` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,560,216 bytes, `b7c8c6646520c7fc8c6a7f33c4b485c1032846cee7812bff374f55755c73b90f`, `0755` | 14,519 bytes, `459004ef7bd9adc5e783e500f19162b5f0b7452f6b4f535c34e12a25a21fd004` | 513 bytes, `5717026a331ac7d8962acfd95c83804e06eeafd56d7f2068d2c5ce8668419ed9` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.6`.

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

[Run 51546411104](https://github.com/Binary-Balance/seshat/actions/runs/51546411104) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
