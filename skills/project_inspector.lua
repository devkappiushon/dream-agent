-- @skill project_inspector
-- @description List the files in a project
-- @capability list_files
-- Dream Agent Lua skill (Phase 1: validated by dream-lua, executed in Phase 5)
--
-- A skill is a Lua script. It does NOT get direct filesystem, process or
-- network access. It can only call the capability functions the Rust
-- engine exposes to it (here: context.tools.list_files). The Rust loader
-- (runtimes/lua) validates the declared capabilities before the skill is
-- ever run, and the Phase 5 executor will enforce time and memory limits
-- and validate the skill's output.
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
