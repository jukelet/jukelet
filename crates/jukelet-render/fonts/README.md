# Fonts

The fonts that the renderer's tests use and that the hosts bundle (ADR 0022). They are a build input: replacing
one changes rendered pixels, so the reference images are regenerated in the same pull request.

| File | Font | Version | Source | SHA-256 |
|---|---|---|---|---|
| `NotoSans-Regular.ttf` | Noto Sans Regular, unhinted | 2.015 | `notofonts/notofonts.github.io`, `fonts/NotoSans/unhinted/ttf/`, commit `28b15b4b` | `f3961a9cde016d41a4879aecda1474d3a36d6bf54fa0e4643de029cc2248b0e8` |
| `NotoEmoji[wght].ttf` | Noto Emoji (monochrome), variable weight 300–700 | 3.002 | `google/fonts`, `ofl/notoemoji/`, commit `b979dba4` | `de6c18832938afc99caf132b39d6a30a19bac7f2e812e28db2535b4608d27551` |

Both were downloaded unchanged on 2026-11-29. They are licensed under the SIL Open Font License 1.1, not under
the licences of the code: see `OFL-NotoSans.txt` and `OFL-NotoEmoji.txt`. The licence allows bundling and
redistribution with software; a modified font must not keep the name "Noto".
