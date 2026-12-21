-- @skill todo_scanner
-- @description Find TODO, FIXME and HACK markers in workspace files
-- @capability list_files
-- @capability read_file
-- Dream Agent Lua skill: scans the files it can read (through the
-- Rust capability functions) for TODO / FIXME / HACK markers and
-- reports where they are. It cannot write, delete or run anything.
local skill = {}

skill.name = "todo_scanner"

local MARKERS = { "TODO", "FIXME", "HACK" }

function skill.execute(context)
    local files = context.tools.list_files({
        path = context.project_path
    })
    local findings = {}
    for _, path in ipairs(files) do
        local text = context.tools.read_file({ path = path })
        local line_no = 0
        for line in string.gmatch(text, "[^\n]*") do
            line_no = line_no + 1
            for _, marker in ipairs(MARKERS) do
                if string.find(line, marker, 1, true) then
                    table.insert(findings, {
                        file = path,
                        line = line_no,
                        marker = marker,
                        text = line
                    })
                end
            end
        end
    end
    return {
        success = true,
        files_scanned = #files,
        findings = findings
    }
end

return skill
