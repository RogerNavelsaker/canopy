# canopy

Git-native prompt composition CLI. `.canopy/prompts.jsonl` is the durable source of truth; `.canopy/index.db` is a disposable Turso index rebuilt from it when reading prompts.

```sh
cn init
cn create base --body "Base instructions"
cn create review --extends base --body "Review the changes"
cn list
cn show review
cn render review
cn pin review 1
```

Use `--body -` or omit `--body` to read prompt text from standard input. Prompt names accept `name@version` for explicit version selection.
