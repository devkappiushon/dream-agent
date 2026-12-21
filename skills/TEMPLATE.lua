-- @skill my_skill
-- @description One sentence: what this skill does for the user
-- @capability list_files
-- @capability read_file
-- @capability calculator
--
-- A template for a contributed Lua skill. Copy this file to
-- skills/<your_skill>.lua, fill it in, and test it with:
--   dream skill test skills/<your_skill>.lua
--   dream skill run skills/<your_skill>.lua
--
-- Rules (enforced by the loader — see docs/SKILLS.md):
-- 1. Only these capabilities exist: list_files, read_file,
--    calculator. Anything else fails validation and the skill
--    does not install.
-- 2. No `io`, `os`, `require`, `dofile`, `load`, `package`,
--    `debug`: Lua never gets direct filesystem, process or
--    network access. Sensitive operations go through the
--    Rust-controlled capability interfaces only.
-- 3. Return a table with boolean `success` (and whatever else
--    is useful). 32 MiB memory, 2,000,000-instruction budget.
-- 4. `print` output is captured into `print_log`, not stdout.
local skill = {}

skill.name = "my_skill"

function skill.execute(context)
    -- context.project_path: the workspace root (string).
    -- context.tools.list_files({ path = ... })
    -- context.tools.read_file({ path = ... })  -- 256 KiB cap
    -- context.tools.calculator({ expression = "2+2" })
    local files = context.tools.list_files({
        path = context.project_path
    })
    return {
        success = true,
        total_files = #files,
    }
end

return skill
