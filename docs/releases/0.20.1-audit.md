# 0.20.1 release notice audit

Captured 2026-12-08. Native audit complete; local install and publication checks remain.

Build source [108a8f6ba995bca3610bb3413cc31ee7569a90e0](https://github.com/Binary-Balance/seshat/commit/108a8f6ba995bca3610bb3413cc31ee7569a90e0), ref `refs/pull/386/merge`.

Reviewed head [ed72431637f595e86298b269fef400ad5d593a7c](https://github.com/Binary-Balance/seshat/commit/ed72431637f595e86298b269fef400ad5d593a7c), [pull request](https://github.com/Binary-Balance/seshat/pull/386).

| source directory | Git tree |
| --- | --- |
| `crates` | `bf224244560a39226298b40c34de6175bada800c` |
| `packages` | `9c2898a64617315f36cb8e74a225917a635e5364` |
| `packaging` | `39febaf8579d30888c37bea1ba7271963ddece65` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [47960615730](https://github.com/Binary-Balance/seshat/actions/runs/47960615730), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,264,212 | `fc4b16f59394e164e7cd8087be49133108d26bd6238aa297d138fc31e7c47834` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [47960615771](https://github.com/Binary-Balance/seshat/actions/runs/47960615771), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,192,569 | `69dad862c103b5e64183f0fa4cb148af9d33a00acf561d8b81d226d1de0df392` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [47960615734](https://github.com/Binary-Balance/seshat/actions/runs/47960615734), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,196,372 | `0afcbbaa12e665fd0aadda810a7e75a1f852498b28964d95241197c81c0c8407` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [47960615734](https://github.com/Binary-Balance/seshat/actions/runs/47960615734), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,161,316 | `96965c4ae8b4c79eb23a91763506e225aedda9702c8bc22a7f2110089d23668a` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [47960615993](https://github.com/Binary-Balance/seshat/actions/runs/47960615993), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,227,195 | `60fafcd9efacc281a6dcfe928c854cc5867e9f2e6e52663939a3a4944e930a75` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [47960615800](https://github.com/Binary-Balance/seshat/actions/runs/47960615800), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,318,193 | `683c9b7d7a97b7dc4bca5266b2bff81dba4d6e212465c5a6febfcb045d4283fe` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [47960615800](https://github.com/Binary-Balance/seshat/actions/runs/47960615800), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,243,021 | `2db41c3d814d205f884633edef9f9d9477aa077cc979b42e7e70f4911662b05c` |
| `@binary-balance/seshat` | `universal` | [47960615730](https://github.com/Binary-Balance/seshat/actions/runs/47960615730), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,912 | `c9feecd44188d943ca8ea7d6ac7b1e3d750694b904b2f92375b618af05e85d12` |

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
| `linux-x64` | `package/bin/seshat`, 2,779,312 bytes, `9547a539b2f3bd3200eeb4c06b0e17fabe5a1036136985cddf90df5e38b131e7`, `0755` | 9,971 bytes, `b1133acc81e9ae8d0f7e80d37135dc3bd7667e033be7c607440161e835204ebf` | 498 bytes, `fc6a4106f3c6efd2560ed6df2450964fced7b518fb7a29f037777f6f021011a2` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,474,784 bytes, `3dfc10c96e2c91160749ae63beab56f16d1bcc73b5464fdaf2aef26b445c2d80`, `0755` | 9,446 bytes, `0e0d181e116ed7e0c8d1645c878c77539fbc7baef69b92a4f96271de268e4e81` | 504 bytes, `0aa58f961a1c11e9d879ab3c691452a4d9d7ef4139491e496c5b1fe25c8166ed` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,574,712 bytes, `3ff88802aa57209ba215d076a37e8b01af9c41814506873858e3c539fc72f919`, `0755` | 9,386 bytes, `9c15b8d0a29211a81ed7009d1b883e0e7103fce533dcf9d4b8cd4cc8cd7d2ef5` | 472 bytes, `56de2d4001b4088dd4e71bcc6e804c28a2d79e742a11151439796c8e3bb642a7` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,478,784 bytes, `311da8d570ae8cee7c8ba84d7180e34cd5128552b849f1b8bd3265d6f9d795e0`, `0755` | 9,390 bytes, `a10e6a96cc5496bf1094dc3e1867ac44b611861c21cbfd99e36ea2792f195b09` | 478 bytes, `9f4cb4f493cf50e21d5d0537f79f218cce0058a515e0ba6c0efd22e70ea454e7` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,916,864 bytes, `d1fb6b5c68f835b3537ab7da63de60db8518c3bdf8f88ea459c1e1472648def5`, `0644` | 10,281 bytes, `0afa13024ce89e0c3eaf430b3f12cec94466dd2340753a8b2a1e6adadfaddd04` | 473 bytes, `1e43a35fe16c95e285d02db128ae8bacf27599f61c00771144fd541dff856411` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,851,576 bytes, `a21022e4cb139a714a4b9293d8b4b66ccdb0d558960d5cdeb4ed5ac241da28c2`, `0755` | 14,517 bytes, `8799ee5f8bac7060c680e7e006cc713b0f2cf774e84c66ea5c24cde251605cfc` | 507 bytes, `0dbccfaa5d44f05f19b461f57a095790f8d5544233072081d00e9b689008623d` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,494,680 bytes, `11e5bf08068202096588c3bf184e5cd6495daf9466950bcab5b18a7c5cbdd173`, `0755` | 14,519 bytes, `79c5dfe2b81f4c8d20288ff096130b12d800c07aafc9163cb846541d2864206c` | 513 bytes, `147a64581e1b2ac5f9a6da6a5c80301a75cdec4dd5fdd7c1b747a56d7d71b1b3` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.0`.

| check | matches previous release |
| --- | --- |
| Dependency inventory | false |
| Runtime notice assets | true |
| Rust toolchain | true |

Notice bytes changed from 2057917 to 2057917; SHA-256 changed from 890de6ea484f036b81a26b4b9bc42e926c2efc32a35344ec156a20f9bba1f3f8 to d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da.

| item | added | removed | changed |
| --- | ---: | ---: | ---: |
| Dependencies | 0 | 0 | 1 |
| Runtime notice assets | 0 | 0 | 0 |

```json
{
  "added": [],
  "removed": [],
  "changed": [
    {
      "previous": {
        "name": "serde_json",
        "version": "1.0.151",
        "license": "MIT OR Apache-2.0"
      },
      "current": {
        "name": "serde_json",
        "version": "1.0.157",
        "license": "MIT OR Apache-2.0"
      }
    }
  ]
}
```

Rust toolchain: `rustc 1.98.1 (48a229cea 2026-09-01)` → `rustc 1.98.1 (48a229cea 2026-09-01)`.

## Windows runtime

[Run 47960615709](https://github.com/Binary-Balance/seshat/actions/runs/47960615709) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
