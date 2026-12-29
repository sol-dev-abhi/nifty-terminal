# Contributing

Ideas, bug reports and pull requests are welcome.

1. For anything big, open an issue first.
2. `cargo test --release` must pass. It works offline, without keys.
3. Try your change in `demo`. Add a test for logic.
4. Keep the pull request to one thing and say why.

**Please never include** API keys, tokens, `.env`, your trades or positions, or market data files, also not in screenshots. Use `demo` for pictures.

**We won't merge** profit claims, buy / sell advice, rules shown without a backtest or the words "not tested", order tools for AI, or weaker
safety defaults.

Using an AI assistant? Point it at [AGENTS.md](AGENTS.md). You are still responsible for what it writes. If you edit the skill, change both copies
(`.claude/skills` and `.agents/skills`); CI checks that they match.

By contributing you agree that your work is under the [MIT license](LICENSE).
