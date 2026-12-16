# Audio Languages & Release Scoring

Mediarr ranks Prowlarr torrent releases declaratively using two complementary systems: audio/dub language preferences and keyword scoring rules.

## Audio & Dub Language Preferences (`[media.languages]`)

```toml
[media.languages]
preferred = ["original", "es-ES", "en"]
prefer_dual_audio = true
strict = false
```

- **`preferred`**: Ordered list of preferred audio languages.
  - `"original"` dynamically resolves to each movie or TV show's TMDB `original_language` (e.g. `"ja"` for anime, `"ko"` for Korean drama, `"en"` for English).
  - Regional Spanish dubs are distinguished: `"es-ES"` (Castellano), `"es-419"` (Latino), or `"es"` (any Spanish).
- **`prefer_dual_audio`**: Awards a bonus to Dual/Multi audio releases that match your preferred languages.
- **`strict`**:
  - When `false` (default), explicitly unwanted dubs (e.g. French or Russian when not in `preferred`) are rejected while unmarked/original releases remain eligible.
  - When `true`, auto-grab requires a detected match against `preferred`.
- **Per-title overrides**: Admins can override language preferences for any individual movie or TV show directly on its detail page.

## Release Scoring Rules (`[[indexers.scoring_rules]]`)

Define repeatable `[[indexers.scoring_rules]]` blocks to reward preferred resolutions, codecs, and sources—or disqualify low-quality rips:

```toml
[[indexers.scoring_rules]]
name = "prefer_1080p"
keywords = ["1080p"]
score = 150
negate = false

[[indexers.scoring_rules]]
name = "prefer_4k"
keywords = ["2160p", "4k", "uhd"]
score = 120
negate = false

[[indexers.scoring_rules]]
name = "prefer_webdl_bluray"
keywords = ["web-dl", "webdl", "bluray", "blu-ray", "remux"]
score = 80
negate = false

[[indexers.scoring_rules]]
name = "reject_cam"
keywords = ["cam", "camrip", "hdcam", "ts", "telesync", "screener"]
score = -10000
negate = false
```

When `negate = true`, the rule's `score` is applied if **none** of the keywords match the release title.
