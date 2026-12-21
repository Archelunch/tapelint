local function check()
  local client = assert(vim.lsp.start({ name = "tapelint", cmd = { "tapelint", "lsp" } }))
  local ns = vim.lsp.diagnostic.get_namespace(client)
  local function issues()
    return vim.diagnostic.get(0, { namespace = ns })
  end
  assert(vim.wait(10000, function() return #issues() > 0 end), "Missing Tapelint diagnostic")
  local issue = issues()[1]
  assert(issue.code == "TL001" and issue.lnum == 11)
  assert(issue.severity == vim.diagnostic.severity.WARN)
  local params = {
    textDocument = vim.lsp.util.make_text_document_params(),
    range = { start = { line = 11, character = 10 }, ["end"] = { line = 11, character = 18 } },
    context = { diagnostics = {}, only = { "source.fixAll" } },
  }
  local response = vim.lsp.buf_request_sync(0, "textDocument/codeAction", params, 5000)
  local action = assert(response[client].result[1])
  assert(action.kind == "source.fixAll.tapelint")
  vim.lsp.util.apply_workspace_edit(action.edit, "utf-16")
  assert(vim.wait(10000, function() return #issues() == 0 end), "Stale diagnostics after edit")
  local text = table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), "\n")
  assert(text:find('"rhs"') < text:find('"result"') and vim.bo.modified)
  print("Tapelint editor check passed", vim.version().major, vim.version().minor)
end

local ok, err = pcall(check)
if not ok then
  print(err)
  vim.cmd("cquit")
end
vim.cmd("qa!")
