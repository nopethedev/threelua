# AI tools (MCP)

ThreeLua has an MCP server, so AI programs that support the [Model Context Protocol](https://modelcontextprotocol.io) can build and script in the editor. You see every change as it happens, and Ctrl+Z takes it back.

## Connecting

In the editor, open **Help > Connect an AI**. It shows the texts below with the right path filled in.

Claude Code, once in a terminal:

```bash
claude mcp add threelua -- "C:\path\to\ThreeLua.exe" mcp
```

Other programs, in their MCP settings:

```json
{
  "mcpServers": {
    "threelua": { "command": "C:\\path\\to\\ThreeLua.exe", "args": ["mcp"] }
  }
}
```

Then open your project in ThreeLua and ask, for example: "Build a small castle with a gate that opens when I walk up to it, and test it."

## Which project it works on

- The project that is open in the editor.
- `threelua mcp <folder>` always uses that project.
- The AI can also open or create a project by its path.

When no editor window shows the project, changes are saved straight to its files.

## What it can do

Look at the object tree, create and change objects, write scripts, make animations, change settings, look things up in the reference, take screenshots, play the game in your window, run a private test copy that reports script errors, save, and publish. The full list is in [MCP tools](mcp-tools.md).

## Safety

- The editor only listens on your own computer, and each connection needs a random key that is stored in your user folder.
- Switch it off with **Allow MCP connections** in **Editor settings**.
- Scripts can only do what game scripts can do. They cannot reach files outside the game's save data.
- `publish` can write a game into any folder the AI names, and `create_project` makes folders. Your AI program may ask you before each call.
