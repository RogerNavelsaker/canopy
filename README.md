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

`import FILE.md --name NAME` reads YAML frontmatter and splits `##` headings into sections; use `--no-split` for a single body and repeat `--tag` to add tags. Markdown emission writes inherited frontmatter and resolved mulch in YAML; TypeScript emission exports them as `metadata`. `render NAME --details` reports resolved sections, frontmatter, and mulch. Mulch blocks support `prime.domains`, `prime.files`, `budget`, and `on_empty` (`skip`, `warn`, or `error`); `extends_mulch: true` merges parent and mixin blocks. Add a section regex check with `schema rule add NAME --section SECTION --pattern REGEX --message MESSAGE`; `validate` checks inherited sections against required sections and rules.

`canopy init --with-acip` seeds an `acip-inoculation` fragment for framing untrusted external content. Compose it with `extends` or a mixin. `render` and `emit` accept `--tier core|full` (default `full`); core excludes sections explicitly marked `required: false`, while unmarked sections remain. `--max-tokens N` rejects output exceeding the estimated budget before writing; emit counts the complete generated file, including metadata. Estimates count Unicode characters divided by four, rounded up, and are not tokenizer counts.

`canopy audit [FILE...] [--max-tokens N] [--check-refs]` audits the latest active prompts and supplied text files. It reports per-item estimated tokens, surviving inherited section overhead, repeated blank-line-separated blocks, and whether each item exceeds the budget. Reference checking is heuristic: it checks local path-like Markdown links, backtick references, and `@` references relative to the current directory; it also checks `$name` and `skill:name` against `.agents/skills`, `.claude/skills`, and `~/.agents/skills`. It cannot detect every reference or discover skills registered elsewhere.
