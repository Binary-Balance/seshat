# 0.20.5 release notice audit

Captured 2026-12-17. Native audit complete; local install and publication checks remain.

Build source [1e9f162ca075eef466df9c629494119ddf954743](https://github.com/Binary-Balance/seshat/commit/1e9f162ca075eef466df9c629494119ddf954743), ref `refs/pull/447/merge`.

Reviewed head [9cc3480a05d18adc73cf4d73ae4cf9f8493a1ae9](https://github.com/Binary-Balance/seshat/commit/9cc3480a05d18adc73cf4d73ae4cf9f8493a1ae9), [pull request](https://github.com/Binary-Balance/seshat/pull/447).

| source directory | Git tree |
| --- | --- |
| `crates` | `939155d8fa9cd273599e45a81e59e435895b6d3c` |
| `packages` | `7306f035fa773f479834acccfb0a5134d127f168` |
| `packaging` | `c43c08e1f0af5586141690c5a2f39b1106945104` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [50051142866](https://github.com/Binary-Balance/seshat/actions/runs/50051142866), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,269,026 | `5658e88f2632216890ccc788158c68e1769014ebd24c9e6dcd136380d5d445a3` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [50051143055](https://github.com/Binary-Balance/seshat/actions/runs/50051143055), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,197,343 | `c2ac3dd2827444fedd6bcaacff35b3034d8edbe8bcf653950fa4a7e644be5ce9` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [50051142994](https://github.com/Binary-Balance/seshat/actions/runs/50051142994), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,201,052 | `603d1089f17a9143c9ceb83a27d5834ba484c46e2f09e7c743f650f9edd7d96f` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [50051142994](https://github.com/Binary-Balance/seshat/actions/runs/50051142994), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,166,201 | `a7310db5fa730243b643c0b61c284e6ba70d46fb8aec7ffc47ee62d36b4710a5` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [50051142942](https://github.com/Binary-Balance/seshat/actions/runs/50051142942), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,234,659 | `84f760cd84178a28aefc769efe06652abbb67bb3d72bd68bc5ec3747d78e3ed0` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [50051142888](https://github.com/Binary-Balance/seshat/actions/runs/50051142888), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,325,665 | `6026f0362c0856587298fb5be7598aefcd3b39c922d86746a3c4481f17096ea2` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [50051142888](https://github.com/Binary-Balance/seshat/actions/runs/50051142888), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,249,336 | `9bed988299d41757f5b41eae2d8de290bc5cbc316490d7bb229b879aee2d42bc` |
| `@binary-balance/seshat` | `universal` | [50051142866](https://github.com/Binary-Balance/seshat/actions/runs/50051142866), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,952 | `52b2635254e92c6d4925ba25ca19e07e57f29308e89cec50b79b3e955de45760` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `05a083ed62f77bb23144be6b7b487a5630842f5094557ae47f541e33b53217c5` | `0644` |
| `package/README.md` | 9,621 | `90582406983b88d13de9cc2b3c7ddc1d245b84a2e989091c72a7c0a298725436` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,795,128 bytes, `2a65c0757d82071eb8cd9fc3a3ebd388aba6ce70306d8eb4d3b70e48f1b783ab`, `0755` | 9,971 bytes, `9ac3788c56155c7da9c593c1c9392a28ce9d3dc23e09bd0fe1196ad35ff3950a` | 498 bytes, `623a4f450cb3498b0cd81acf6e68c4f9c87beb7f06600633b980f025e4e178cf` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,482,976 bytes, `0c174d91a8f712faa710dcb851aff4ad4e65317ceabfce526b843f2c19c16a84`, `0755` | 9,446 bytes, `253b2d1aa4e078d29be1ccf4a002cdc2cf6219e1ed7772c1612b11fd9fe9e76d` | 504 bytes, `39d12b6e17f7f829360f40a1012ae099a1688097739a9fc43a8b0d388286813e` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,591,088 bytes, `326ad22f3bf359b891cb857dcba1f2ee30ffce92f893fa2d193defba0ba90851`, `0755` | 9,386 bytes, `3c8495495e7f29b5cc6624573fe281382d17acd72f668d7f58ae16091a1a4abe` | 472 bytes, `7dc38d9f0f26f3197f75d7241b977b0805f38a90e57dd194afa8e9a950637ef7` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,495,232 bytes, `4ecfcd20b8a39767b8ead426d2c2c29d99cfbfd8718c51f51856b225964cf5f8`, `0755` | 9,390 bytes, `6c86ae58f872cb5e6932f9ae703f43b134f9e2995b09cf8d4895844ab690f140` | 478 bytes, `c8e47421fb12bc41144ec73e77beff4fbf4eacade1a18db46ab457edaf37360d` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,939,392 bytes, `4fe6b7be3463cf088be620a51df486000967417e66998e32901919f1398777b6`, `0644` | 10,281 bytes, `8b3646947f06ac497d3686b8b3ef9315c58419c446b3c1b90326c5a38c5c8396` | 473 bytes, `95f1894b2a98693f64d7fba00832dde7db9f5d677c640462e775aafda762e852` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,867,960 bytes, `43cbcba41ab5f561cad401c481cebc5605e08228b8e24b05e19310ea0bd71fa7`, `0755` | 14,517 bytes, `8a87b172cd757ec511c87c7c01f2439c40622fa23bf4e20618b44ae32e4cb56f` | 507 bytes, `74b7567209d9d52f58ab6115e5fec7915e0a18d376d2ee24a0587f93503bc143` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,560,216 bytes, `3fe2bc9d8a635abc2299c8f5f750714b44eee264ef99afb4fe8b3123a6c0af27`, `0755` | 14,519 bytes, `dea3371e42960d445262b53f1f4ea87c2cf95e470e987df8e9c7186641cddd44` | 513 bytes, `53673b7d28485ba344768cdda6389d9cea002a4179f038170840a8013712b5a7` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.4`.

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

[Run 50051143052](https://github.com/Binary-Balance/seshat/actions/runs/50051143052) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
