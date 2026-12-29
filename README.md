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

Use `update NAME --body TEXT` to append a version. `pin NAME VERSION`, `unpin NAME`, and `archive NAME` also append versions; `history NAME` lists them and `diff NAME FROM TO` compares them. `list` accepts `--tag`, `--status`, and `--extends` filters. `tree`, `validate`, `emit`, `import`, `schema`, and `stats` provide composition, validation, file generation, and store inspection; use each command's `--help` for arguments. Emit chooses `.md` or `.ts` from the output path. `--json`, `--robot`, `--format`, and `--quiet` control output.
