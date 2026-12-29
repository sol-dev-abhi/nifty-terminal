# Use nifty-terminal with your AI tool

`nifty-terminal mcp` is a small server that AI tools start by themselves. It speaks [MCP](https://modelcontextprotocol.io), the common
standard, so one program works in all of them.

**It only reads.** There is no tool to place, change or cancel an order. It never asks Kite for your positions or funds, and never sends
your keys to the AI. What the AI asks for (prices, OI, screens) does go to that AI's company, like anything you paste in a chat.

## Pick the data

| Arguments | Data |
|---|---|
| `mcp demo` | simulated market. Start with this |
| `mcp live` | your Kite account. Run `nifty-terminal login` that day first, and **close the open terminal**: Kite allows 3 connections per app and it uses all 3 |
| `mcp replay 2026-12-18 10:30` | a day you saved with `fetch` |

Below, replace `/full/path/to/nifty-terminal` with the real path. To find it, run `pwd` in the folder with the program
(from source: `…/nifty-terminal/target/release/nifty-terminal`). On Windows use `C:\\path\\to\\nifty-terminal.exe` in JSON, with double backslashes.

## ChatGPT desktop and Codex

They share one settings file. In a terminal:

```bash
codex mcp add nifty-terminal -- /full/path/to/nifty-terminal mcp demo
```

Without the Codex command: ChatGPT desktop → **Settings → MCP servers → Add server → STDIO**. Command: the full path. Arguments: `mcp` and `demo`.
Save, then **Restart**. Or add this to `~/.codex/config.toml`:

```toml
[mcp_servers.nifty-terminal]
command = "/full/path/to/nifty-terminal"
args = ["mcp", "demo"]
```

ChatGPT in the **browser** can't start programs on your computer. There, paste the output of `nifty-terminal snapshot live`.
[OpenAI's guide](https://learn.chatgpt.com/docs/extend/mcp)

## Claude Desktop

**Settings → Developer → Edit Config** opens `claude_desktop_config.json`. Add:

```json
{
  "mcpServers": {
    "nifty-terminal": { "command": "/full/path/to/nifty-terminal", "args": ["mcp", "demo"] }
  }
}
```

Quit Claude fully and open it again. [Guide](https://modelcontextprotocol.io/docs/develop/connect-local-servers)

## Claude Code

```bash
claude mcp add nifty-terminal --scope user -- /full/path/to/nifty-terminal mcp demo
```

Inside this repository nothing is needed: it finds `.mcp.json` and the skill by itself (build the app first, then allow the server when asked).
To have the skill everywhere, copy `.claude/skills/nifty-terminal` to `~/.claude/skills/`. [Guide](https://code.claude.com/docs/en/mcp)

## Cursor

Put the JSON from *Claude Desktop* above in `~/.cursor/mcp.json`, then switch the server on in Cursor's MCP settings. Inside this repository
`.cursor/mcp.json` is ready. [Guide](https://cursor.com/docs/mcp)

## Grok Build

```bash
grok mcp add nifty-terminal -- /full/path/to/nifty-terminal mcp demo
```

[Guide](https://docs.x.ai/build/features/mcp-servers)

## Anything else

VS Code, Windsurf, Zed, Gemini CLI and most others accept an MCP "stdio" server: command = the path, arguments = `mcp demo`.

No MCP at all? Let the tool run commands, or paste their output:

```bash
nifty-terminal snapshot live            # key numbers as JSON
nifty-terminal show glance live         # a screen as text
```

and give it [`SKILL.md`](../.claude/skills/nifty-terminal/SKILL.md) as instructions.

## What it can call

| Tool | Gives |
|---|---|
| `market_snapshot` | spot, future vs VWAP, PCR, max pain, walls, OI zones, IV, VIX, direction with reasons, summary |
| `option_chain` | strikes around the money with price, OI, change, volume, bid / ask, IV, delta, theta |
| `signals` | the latest rule-based readings and where each is wrong |
| `screen` | any of 12 screens as text |
| `replay_jump` | moves the replay clock (replay only) |

All but the last take `index`: NIFTY, BANKNIFTY or SENSEX.

## Try asking

- *Take a NIFTY snapshot. What agrees, what disagrees, and what would change the picture?*
- *Show the VWAP screen and explain every line to a beginner.*
- *Which strikes have the most call and put OI, and is it growing or shrinking?*
- *(replay) Jump 30 minutes at a time and tell me when the picture changed.*

AI tools make mistakes with numbers. Check against the terminal, and don't trade because a chatbot sounded sure.
**Never paste your API secret, `.env`, or the login address into a chat.**

## It doesn't connect

1. Run the same command yourself: `/full/path/to/nifty-terminal mcp demo`. It should wait silently. `Ctrl-C` stops it.
2. Use the full path, not `~`.
3. macOS blocks a downloaded build until you allow it: [Install](INSTALL.md#macos).
4. Live: `nifty-terminal snapshot live` shows the real error, usually an expired login.
