-- @skill workspace_stats
-- @description Count files by extension and compute shares with the calculator
-- @capability list_files
-- @capability calculator
-- Dream Agent Lua skill: workspace statistics. It counts files by
-- extension and uses the Rust calculator capability for percentages —
-- Lua never runs shell commands or reads files itself.
local skill = {}

skill.name = "workspace_stats"

function skill.execute(context)
    local files = context.tools.list_files({
        path = context.project_path
    })
    local by_ext = {}
    for _, path in ipairs(files) do
        local ext = string.match(path, "%.([%w]+)$") or "(none)"
        by_ext[ext] = (by_ext[ext] or 0) + 1
    end
    local total = #files
    local shares = {}
    for ext, count in pairs(by_ext) do
        local pct = context.tools.calculator({
            expression = tostring(count) .. " * 100 / " .. tostring(total)
        })
        shares[ext] = pct
    end
    return {
        success = true,
        total_files = total,
        by_extension = by_ext,
        percent_by_extension = shares
    }
end

return skill
