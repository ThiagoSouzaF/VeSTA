// How each CLI is launched for a chat: executable, arguments, environment and permission policy per mode.
const fs = require('node:fs');
const { CODEX_PRIVATE_ARGS } = require('../../app/privacy.cjs');
const drael = require('../drael.cjs');
const { QUEST_SERVER, memoryServer, mcpTools } = require('./mcp-servers.cjs');

// What the quest's own chat may never do in Claude (it acts on the quest through vesta-quest only).
const LEAD_DENIED_TOOLS = ['Edit', 'Write', 'MultiEdit', 'NotebookEdit', 'Bash', 'PowerShell', 'Monitor'];
// A confined chat (chat.confine: a hidden chat that edits only its own folder, e.g. the scene generation): edits go
// through VeSTA's own answer (ai/permissions.cjs confinedAnswer: only <folder>/scene.html), nothing runs commands or
// reaches the web, no MCP server is attached, and no configuration of the folder itself is loaded (Claude
// --setting-sources user + --strict-mcp-config; OpenCode OPENCODE_DISABLE_PROJECT_CONFIG), on top of the folder being
// wiped of everything but scene.html before each turn (teams/scene-gen.cjs).
// Known limit (Codex): its read-only sandbox does not ask before READING; the app-server has no approval policy that
// covers every command (`untrusted` still runs the ones it deems safe, like reading a file), so a confined Codex can
// read files the Windows user can read. Writes, the network and commands that need more than reading are refused.
const CONFINED_DENIED_TOOLS = ['Bash', 'PowerShell', 'Monitor', 'WebFetch', 'WebSearch', 'NotebookEdit', 'Task'];
// Chat modes: 'edit' = full access, 'ask' = the agent asks the user before acting, 'read' = consultation only.
const MODES = ['ask', 'edit', 'read'];
const modeOf = (chat) => (MODES.includes(chat.mode) ? chat.mode : 'edit');
// Reasoning effort of a chat ('' = the CLI's default). Claude takes all of them; Codex tops out at xhigh.
const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];
const effortOf = (chat) => (EFFORTS.includes(chat.effort) ? chat.effort : '');
const codexEffort = (e) => (e === 'max' ? 'xhigh' : e);
// How each CLI is launched. Claude speaks stream-json both ways (its permission requests arrive on stdout and are
// answered on stdin); Codex runs its app-server (JSON-RPC with approval requests); OpenCode runs its HTTP server.
// `endpoint` = AI Memory; `extra` = more MCP servers (entries, see questServer), e.g. the quest chat's own.
// attachDir: one folder or a list (the chat's attachments, the Skill System it has on) read outside the project.
function command(chat, exe, endpoint, { attachDir = null, extra = [] } = {}) {
  const dirs = [].concat(attachDir || []).filter((d) => fs.existsSync(d));
  const servers = [memoryServer(endpoint), ...extra].filter(Boolean);
  if (chat.provider === 'drael') {
    if (chat.confine)
      throw new Error('O Drael não tem como limitar a edição a uma pasta. Use Claude, Codex ou OpenCode.');
    return drael.command(chat, exe, servers);
  }
  const confined = !!chat.confine;
  const mode = modeOf(chat),
    mem = mcpTools(chat.provider, confined ? [] : servers);
  if (chat.provider === 'codex') {
    const policy =
      confined || mode === 'ask'
        ? { approvalPolicy: 'on-request', sandbox: 'read-only' }
        : { approvalPolicy: 'never', sandbox: mode === 'edit' ? 'danger-full-access' : 'read-only' };
    return {
      exe,
      args: [
        'app-server',
        ...CODEX_PRIVATE_ARGS,
        ...(effortOf(chat) ? ['-c', 'model_reasoning_effort="' + codexEffort(effortOf(chat)) + '"'] : []),
        ...mem.args,
      ],
      env: mem.env,
      thread: { ...policy, ...(chat.model ? { model: chat.model } : {}) },
      resume: chat.sessionId || null,
    };
  }
  if (chat.provider === 'claude') {
    // Even with full access, Claude still asks before touching protected files (settings, .git): those go to the user too.
    // The quest chat is read-only too, but it must act on the quest through its MCP tools. Claude's plan mode makes the
    // model itself refuse any action ("plan mode is active"), so there it runs in the default mode with every tool that
    // edits or executes denied and no prompt channel: anything not allowed (the MCP tools) is refused outright.
    const lead = mode === 'read' && servers.some((x) => x.name === QUEST_SERVER);
    // Confined: every edit is asked (default mode, never acceptEdits) and answered by confinedAnswer; only the user's
    // own settings load (a .claude/settings.json of the folder could bring hooks, a statusLine or an apiKeyHelper).
    const permission = confined
      ? [
          '--permission-mode',
          'default',
          '--permission-prompt-tool',
          'stdio',
          '--setting-sources',
          'user',
          '--strict-mcp-config',
          '--disallowedTools',
          ...CONFINED_DENIED_TOOLS,
        ]
      : lead
        ? ['--permission-mode', 'default', '--disallowedTools', ...LEAD_DENIED_TOOLS]
        : mode === 'read'
          ? ['--permission-mode', 'plan', '--permission-prompts', 'none']
          : [
              '--permission-mode',
              mode === 'edit' ? 'bypassPermissions' : 'default',
              '--permission-prompt-tool',
              'stdio',
            ];
    return {
      exe,
      args: [
        '--print',
        '--input-format',
        'stream-json',
        '--output-format',
        'stream-json',
        '--verbose',
        '--include-partial-messages',
        ...permission,
        ...mem.args,
        // The chat's attachments live outside the project folder: let Claude read them without asking.
        ...dirs.flatMap((d) => ['--add-dir', d]),
        ...(chat.model ? ['--model', chat.model] : []),
        ...(effortOf(chat) ? ['--effort', effortOf(chat)] : []),
        ...(chat.sessionId ? ['--resume', chat.sessionId] : []),
      ],
      env: mem.env,
    };
  }
  const permission = confined
    ? { edit: 'ask', bash: 'deny', webfetch: 'deny', websearch: 'deny', external_directory: 'deny', question: 'deny' }
    : mode === 'read'
      ? { edit: 'deny', bash: 'deny', webfetch: 'allow', question: 'deny' }
      : mode === 'ask'
        ? { edit: 'ask', bash: 'ask', webfetch: 'ask', external_directory: 'ask', question: 'deny' }
        : { edit: 'allow', bash: 'allow', webfetch: 'allow', question: 'deny' };
  // The chat's attachments live outside the project: the agent may read exactly that folder without asking.
  if (dirs.length)
    permission.external_directory = {
      '*': 'ask',
      ...Object.fromEntries(dirs.map((d) => [d.replaceAll('\\', '/') + '/*', 'allow'])),
    };
  const slash = chat.model ? chat.model.indexOf('/') : -1;
  return {
    exe,
    args: ['serve', '--hostname', '127.0.0.1'],
    env: {
      ...mem.env,
      OPENCODE_PERMISSION: JSON.stringify(permission),
      // Confined: the folder's opencode.json / .opencode (plugins, local MCP) are not loaded.
      ...(confined ? { OPENCODE_DISABLE_PROJECT_CONFIG: '1' } : {}),
    },
    model: slash > 0 ? { providerID: chat.model.slice(0, slash), modelID: chat.model.slice(slash + 1) } : null,
    agent: confined ? 'build' : mode === 'read' ? 'plan' : chat.agent || 'build',
    resume: chat.sessionId || null,
  };
}
module.exports = { MODES, modeOf, EFFORTS, effortOf, LEAD_DENIED_TOOLS, CONFINED_DENIED_TOOLS, command };
