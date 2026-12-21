-- @skill file_summarizer
-- @description Summarise every file in a project: line counts per file
-- @capability list_files
-- @capability read_file
-- Dream Agent Lua skill: summarises the files in a project.
-- It only gets the capabilities it declared. It cannot touch the
-- filesystem directly, run processes or use the network — every file
-- access goes through the Rust capability functions.
local skill = {}

skill.name = "file_summarizer"

function skill.execute(context)
    local files = context.tools.list_files({
        path = context.project_path
    })
    local summary = {}
    local total_lines = 0
    for _, path in ipairs(files) do
        local text = context.tools.read_file({ path = path })
        local lines = 0
        for _ in string.gmatch(text, "[^\n]*\n?") do
            lines = lines + 1
        end
        -- The gmatch above counts one extra empty match at the end.
        if lines > 0 then lines = lines - 1 end
        summary[path] = lines
        total_lines = total_lines + lines
    end
    return {
        success = true,
        files = #files,
        total_lines = total_lines,
        summary = summary
    }
end

return skill
