# An AI assistant

`jukelet mcp` lets an AI assistant use the node over the Model Context Protocol (MCP). The assistant starts the
command and speaks to it on its standard input and output. The command asks the node at `127.0.0.1:7878`, or at the
address given with `--node`.

```mermaid
flowchart LR
  A["Assistant"] -- "MCP on stdin and stdout" --> M["jukelet mcp"]
  M -- "HTTP on 127.0.0.1:7878" --> N["jukeletd"]
```

## Connect it

An assistant that reads its MCP servers from a JSON file, as Claude Code reads `.mcp.json`, takes:

```json
{
  "mcpServers": {
    "jukelet": {
      "command": "/usr/local/bin/jukelet",
      "args": ["mcp"]
    }
  }
}
```

With Claude Code, the same from a terminal:

```sh
claude mcp add jukelet -- /usr/local/bin/jukelet mcp
```

On another computer, the assistant starts that computer's `jukelet`, say `/opt/jukelet/bin/jukelet`, with the same
`args`, while the SSH tunnel of [the installation](../install.md), section 7, is open.

## What it may do

It reads what the node can tell: what each output plays, what each surface shows, the rules and their log,
favourites, series, and searches of the sources. It presses keys, stops what an output plays, and marks favourites.

A press goes through the same checks as a finger on the device. A key with a PIN asks for the PIN on the device,
and rules and limits refuse a press as they refuse a finger's.

Anything else is refused with the reason, and the node is not asked: changing the configuration, setting the node
up, managing or listing users, reading the audit trail, signing accounts in, switching modes, resetting a limit.
[MCP tools](../reference/mcp-tools.md) lists every tool, and each that is refused.

## Who it is to the node

The node takes every program on its own machine for an administrator, this command too. Give an assistant this
command only on a machine whose users you trust with the node.

The command speaks MCP 2026-07-28, and 2025-11-25 and 2025-06-18 to an assistant that opens with `initialize`. It
writes nothing but the protocol's messages to its standard output.
