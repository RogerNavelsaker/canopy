# canopy

Git-native prompt composition CLI. `.canopy/prompts.jsonl` is the durable source of truth; `.canopy/index.db` is a disposable Turso index rebuilt from it when reading prompts.

```sh
canopy init
canopy create base --body "Base instructions"
canopy create review --extends base --body "Review the changes"
canopy list
canopy show review
canopy render review
canopy pin review 1
canopy doctor
canopy completions bash
```

Use `--body -` or omit `--body` to read prompt text from standard input. Prompt names accept `name@version` for explicit version selection.
