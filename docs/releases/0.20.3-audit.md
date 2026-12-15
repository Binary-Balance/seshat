# 0.20.3 release notice audit

Captured 2026-12-12. Native audit complete; local install and publication checks remain.

Build source [4fabb0bdbcb6cd962db7952c54c51f538dfbd0bc](https://github.com/Binary-Balance/seshat/commit/4fabb0bdbcb6cd962db7952c54c51f538dfbd0bc), ref `refs/pull/397/merge`.

Reviewed head [7feb9937937e2109fe4f439acc63e5d9ad7865c2](https://github.com/Binary-Balance/seshat/commit/7feb9937937e2109fe4f439acc63e5d9ad7865c2), [pull request](https://github.com/Binary-Balance/seshat/pull/397).

| source directory | Git tree |
| --- | --- |
| `crates` | `4cff9000dbd5992ac5de997352978e627821648b` |
| `packages` | `7306f035fa773f479834acccfb0a5134d127f168` |
| `packaging` | `40accb73f517f74dfb78bbfbc943ea8d753ac7d9` |

| package | target | run and artifact | archive | bytes | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `@binary-balance/seshat-linux-x64` | `linux-x64` | [48962123466](https://github.com/Binary-Balance/seshat/actions/runs/48962123466), `linux-x64-package-proof` | `seshat-linux-x64-release.tgz` | 1,267,819 | `39d8e53568175afc7ffbc5cbae13b48f4df5b84c201c15c13f62db7df056dd57` |
| `@binary-balance/seshat-linux-arm64` | `linux-arm64` | [48962123448](https://github.com/Binary-Balance/seshat/actions/runs/48962123448), `linux-arm64-package-proof` | `seshat-linux-arm64-release.tgz` | 1,194,912 | `a1b1b7dc48a28050adac661b91e81185a72ecac5c14aad3522fbf9bacb920882` |
| `@binary-balance/seshat-darwin-x64` | `darwin-x64` | [48962123387](https://github.com/Binary-Balance/seshat/actions/runs/48962123387), `macos-x64-package-proof` | `seshat-darwin-x64-release.tgz` | 1,198,763 | `72e7446bac3a4bcce39de21cc89ddf842f19c643d335838fef39ee46cfb49e1c` |
| `@binary-balance/seshat-darwin-arm64` | `darwin-arm64` | [48962123387](https://github.com/Binary-Balance/seshat/actions/runs/48962123387), `macos-arm64-package-proof` | `seshat-darwin-arm64-release.tgz` | 1,164,105 | `8c7a41d2bef9df44afa0dd822ac8eb6849d9f19cdadc36aacdf33d0285edf8ee` |
| `@binary-balance/seshat-win32-x64` | `win32-x64` | [48962123388](https://github.com/Binary-Balance/seshat/actions/runs/48962123388), `windows-x64-package-proof` | `seshat-win32-x64-release.tgz` | 1,232,479 | `ea8641933c89ba1a2bcb082826b11ae03f6a750c7a8aafc54902c83885ca7618` |
| `@binary-balance/seshat-linux-x64-musl` | `linux-x64-musl` | [48962123494](https://github.com/Binary-Balance/seshat/actions/runs/48962123494), `alpine-prerequisites-x64` | `seshat-linux-x64-musl-release.tgz` | 1,323,829 | `e0853c9faebad5bb199e6f67a98f154e1c6ca901f19221e557dd6af0765ba5b6` |
| `@binary-balance/seshat-linux-arm64-musl` | `linux-arm64-musl` | [48962123494](https://github.com/Binary-Balance/seshat/actions/runs/48962123494), `alpine-prerequisites-arm64` | `seshat-linux-arm64-musl-release.tgz` | 1,247,414 | `7e01bfc3a4f6330bafd238df66bfbccfa3850a5b6e0345ad501a4302b9a32514` |
| `@binary-balance/seshat` | `universal` | [48962123466](https://github.com/Binary-Balance/seshat/actions/runs/48962123466), `linux-x64-package-proof` | `seshat-entry.tgz` | 6,952 | `e5c894882836b1ca893c6d7a8d73854af10866656061c4d0a48de8170a300fb1` |

## Canonical entry members

| member | bytes | SHA-256 | mode |
| --- | ---: | --- | --- |
| `package/bin/seshat.mjs` | 6,197 | `b6e6f5545362990278794679e57718c52dcf0ca9b258691540d49f4d5bf00df8` | `0755` |
| `package/LICENSE` | 1,074 | `d2895ef18f0ba19d7c3e0b8c08a087554bddfb2f3cacb22343b412f3b32cbd91` | `0644` |
| `package/package.json` | 870 | `24dd36f2a0da07397a1da674faf908dfa3a44b172c0a8a93ea3ad121f3984bc6` | `0644` |
| `package/README.md` | 9,621 | `90582406983b88d13de9cc2b3c7ddc1d245b84a2e989091c72a7c0a298725436` | `0644` |

## Native members

| target | binary | `BUILD.json` | `package.json` | notices |
| --- | --- | --- | --- | --- |
| `linux-x64` | `package/bin/seshat`, 2,788,992 bytes, `1a84274ef2089b1559ec48932baa85a005bc976986c347b26ecef20768a7d9b7`, `0755` | 9,971 bytes, `7d592f482f84465ced3f7f50391c816645d156f50cef68f344f50686ffd01981` | 498 bytes, `bc50df0cf19afc2bde479564ea0728014cc062dbe027acb9cdfe32128d271aab` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-arm64` | `package/bin/seshat`, 2,478,880 bytes, `70d0566d7a714adeae4d245547bfc535e6adccccc5ee4d20414f22808aa7dbb1`, `0755` | 9,446 bytes, `52d769382e9127b6fa7e53c6c75ee576442684761727fde870cf1700304a5df5` | 504 bytes, `226b10882cecbb9a9ec340f0ab66a37a6630295b9dcd85b8f35589f5c653576d` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-x64` | `package/bin/seshat`, 2,582,824 bytes, `2116762cecd908a04ca6c84767b522c86040b7cf5fb91daadc5787f9d18bc0d5`, `0755` | 9,386 bytes, `0dbadfe4e7ca6df9b7571a7867bc4bc7230bc4aae94281e35905c3ce78d35c4d` | 472 bytes, `87292fa7dca9a344d814fe3aff36620a576b23523d9ab3952c12eaee11f19f7b` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `darwin-arm64` | `package/bin/seshat`, 2,478,784 bytes, `925c63fc413ca87512129c55425967bfeda4fe4a78b0854e74567c49bf7752ad`, `0755` | 9,390 bytes, `36c04b76a6bf4cbe4cd1106a017dee3847dcfeb808ff5d763529c02f88273111` | 478 bytes, `b1c41169d95f6ef8d7bb267091667535419311bd995f4fca9dfc0ba8ae637276` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `win32-x64` | `package/bin/seshat.exe`, 2,932,224 bytes, `fa1d9677558ecbedfa2493f4790189407e8b213302b08c8aaa160733081e5318`, `0644` | 10,281 bytes, `d2431d7263176e6e8391cc7f5375bc028dfacdbc5789f9e3e07a0a50d4699e74` | 473 bytes, `262acb6873849c33b353df3120b437526121231326ea86a9afa235666b2709c3` | 2,057,917 bytes, `d6ea5f36f930e68b2ac705ef6559723e52d779790a202167a5d7d04eb96040da` |
| `linux-x64-musl` | `package/bin/seshat`, 2,859,768 bytes, `1b30e703d5134c82342ef499dec02ee0473e2dd23e349a2fcec4d3da6f0c83b6`, `0755` | 14,517 bytes, `710c64c8553edb4a687a95d5f9d1438c1bfb233b0cd535b5b4ad73a37c120f6a` | 507 bytes, `f427bf2bc0f1a8da9913686e422bc0c59dfab2abc3777dd83972954f3ab4da22` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |
| `linux-arm64-musl` | `package/bin/seshat`, 2,560,216 bytes, `bdc685aee67cf65565463c1d55b01119e054406e53429be30ca65d851781ee0b`, `0755` | 14,519 bytes, `1776bffeab844af54dc22f25aee613f54362ed5c4764492dfd42d4767d5b33ee` | 513 bytes, `a9143de66006849116f447c82371c1a2aaf93ba84863a5c9faf8994deadfd6fb` | 2,103,056 bytes, `373c8856fe0eae13376534724d43b9743d1a45b51c0aa5f14b4ba4498a7cad7a` |

## Previous release comparison

Previous version `0.20.2`.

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

[Run 48962123413](https://github.com/Binary-Balance/seshat/actions/runs/48962123413) passed the runtime proof.

Scenarios: `baseline`, `timeout`, `overflow`, `leaderExit`, `leaderExitRepeat`, `consoleCancellation`.

## Remaining checks

- Run the release local install workflow on all 7 targets.
- Run the read-only publisher dry run against the 8 staged archives and the reviewed revision.
- After publication, verify the 8 registry versions, tarball bytes and provenance against this audit.
- Create the GitHub release with the 8 audited archives.
