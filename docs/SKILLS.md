# Skills — Dream Agent (Phase 5)

> **Status: implemented in v0.5.0.** Real Lua execution, a local-first
> skill marketplace, and a plugin SDK. There is **no online store**:
> skills are installed from local files.

## What a skill is

A skill is a Lua script with a manifest in header comments:

```lua
-- @skill project_inspector
-- @description List the files in a project
-- @version 0.1.0
-- @author dream-team
-- @capability list_files

local skill = {}

skill.name = "project_inspector"

function skill.execute(context)
    local files = context.tools.list_files({
        path = context.project_path
    })
    return {
        success = true,
        files = files
    }
end

return skill
```

The manifest fields:

| Field | Meaning |
| --- | --- |
| `-- @skill <name>` | Required. The skill's name (also the registry key). |
| `-- @description <text>` | Required. What it does; shown in lists and recommendations. |
| `-- @version <x.y.z>` | Optional, default `0.1.0`. |
| `-- @author <name>` | Optional, default `unknown`. |
| `-- @capability <name>` | Repeatable. Capabilities the skill may use. |
| `-- @depends <skill>` | Repeatable. Declared dependencies (recorded, not auto-installed). |

## Capabilities (the only things a skill can do)

A skill can only call the functions the Rust engine exposes, and
only the ones it declares:

| Capability | What it does |
| --- | --- |
| `list_files` | List files under the workspace (hidden dirs skipped, 500-file cap). |
| `read_file` | Read a file under the workspace (256 KiB cap). |
| `calculator` | Evaluate an arithmetic expression (the tested parser, not `eval`). |

There is **no** filesystem write, no process spawn, no network, no
`io`/`os`/`require`/`dofile`/`load` in a skill's Lua environment —
those globals are removed before execution. Every execution is
capped at 32 MiB of Lua memory and 2,000,000 instructions (an
infinite loop is stopped, not hung). The result must be a table
with a boolean `success` field, or the run is rejected.

## CLI — the marketplace (local-first)

```bash
# See the skills shipped with Dream Agent
dream skill bundled

# Install one from a local file (validated before it is registered;
# a forbidden capability refuses the install and installs nothing)
dream skill install skills/project_inspector.lua

# List installed skills, with versions and local ratings
dream skill list

# Inspect a manifest
dream skill info project_inspector

# Search installed skills
dream skill search files

# Run one for real, in a workspace
dream skill run project_inspector --workspace .

# Test one in a scratch workspace (it cannot see real project files)
dream skill test project_inspector

# Rate one 1–5 stars (stored locally in the registry)
dream skill rate project_inspector 5

# Remove one
dream skill uninstall project_inspector

# Recommendations for a goal
dream skill recommend "summarise every file"
```

Recommendations are **simple keyword matching** between the goal's
words and each skill's name + description — the CLI says so in its
output. They are not semantic understanding.

## Where skills live

```
<data-dir>/skills/
  registry.json          # installed manifests + local ratings
  installed/<name>.lua   # the skill files
```

The shipped examples live in the repo's `skills/` directory:

| Skill | Does |
| --- | --- |
| `project_inspector` | List the files in a project. |
| `file_summarizer` | Line counts per file. |
| `todo_scanner` | Find TODO / FIXME / HACK markers with file and line. |
| `workspace_stats` | Count files by extension, shares via the calculator. |

## Writing a skill

```bash
dream plugin new my_plugin     # scaffolds plugins/my_plugin/skill.lua + README.md
dream skill install plugins/my_plugin/skill.lua
dream skill test my_plugin
dream skill run my_plugin
```

Rules that keep a skill trustworthy:

1. Declare every capability you use — an undeclared capability is
   not available at runtime.
2. Return `{ success = true, ... }` on success and
   `{ success = false, error = "..." }` on failure.
3. Never assume the workspace is a particular project — use
   `context.project_path`.
4. Keep it small and single-purpose; compose skills instead of
   growing one giant skill.

## Honest limits (Phase 5)

- The marketplace is local-first only. There is no online store, no
  central ratings, no automatic updates, no dependency resolution
  beyond recording `-- @depends`.
- Skills are Lua only. WASM plugins are a separate extension path
  (see `docs/WASM.md`); a WASM plugin is not a skill and does not
  appear in `dream skill list`.
- A skill cannot write files, run commands, or reach the network —
  by design. If a task needs that, it belongs in a tool, not a skill.
