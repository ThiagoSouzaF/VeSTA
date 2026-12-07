// Where a Skill System comes from: a GitHub repository (pinned to the commit it had when read), a folder on this
// computer (a clone, a plugin), or a group found among the skills an AI already has (detect.cjs). Each becomes a
// candidate: { name, description, entry, skills: [{ name, description, text, files, hasScripts }], origin, tools }.
const fs = require('node:fs'),
  path = require('node:path');
const { UserError } = require('../app/errors.cjs');
const S = require('../skills/sources.cjs');
const G = require('../skills/github.cjs');
const { findSkills } = require('../skills/native.cjs');

// The git checkout holding `dir` (up to 8 folders up): { root, remote, commit } or null. Read from the files, no git.
function gitInfo(dir) {
  let d = path.resolve(dir);
  for (let i = 0; i < 8; i++) {
    const git = path.join(d, '.git');
    if (fs.existsSync(git)) {
      let gitDir = git;
      try {
        // A worktree or submodule: ".git" is a file pointing at the real folder.
        if (fs.statSync(git).isFile())
          gitDir = path.resolve(d, /gitdir:\s*(.+)/.exec(fs.readFileSync(git, 'utf8'))[1].trim());
      } catch {}
      const read = (f) => {
        try {
          return fs.readFileSync(path.join(gitDir, f), 'utf8');
        } catch {
          return '';
        }
      };
      const remote = /\[remote "origin"\][^[]*?url\s*=\s*(\S+)/.exec(read('config'))?.[1] || '';
      const head = read('HEAD').trim();
      let commit = /^[0-9a-f]{40}$/.test(head) ? head : '';
      const ref = /^ref:\s*(\S+)/.exec(head)?.[1];
      if (ref)
        commit =
          read(ref).trim() || new RegExp('^([0-9a-f]{40}) ' + ref + '$', 'm').exec(read('packed-refs'))?.[1] || '';
      return { root: d, remote: remote.replace(/\.git$/, ''), commit };
    }
    const up = path.dirname(d);
    if (up === d) break;
    d = up;
  }
  return null;
}

// How many of the other skills' texts mention this one ("/nome" or the bare name as a word).
const mentionsOf = (skills, name) =>
  skills.filter((k) => k.name !== name && new RegExp('(^|[^a-z0-9-])/?' + name + '(?![a-z0-9-])').test(k.text || ''))
    .length;

// The skill that starts the system: the one whose name prefixes the others ("100x" for "100x-judge"...), else the one
// the others mention most, else the first by name.
function guessEntry(skills) {
  const names = skills.map((k) => k.name).sort();
  const prefixed = names
    .map((n) => [n, names.filter((o) => o.startsWith(n + '-')).length])
    .sort((a, b) => b[1] - a[1])[0];
  if (prefixed && prefixed[1] > 0) return prefixed[0];
  const cited = names.map((n) => [n, mentionsOf(skills, n)]).sort((a, b) => b[1] - a[1])[0];
  return cited && cited[1] > 0 ? cited[0] : names[0];
}
// A readable name: the entry when the others hang from it, else the folder or repository.
function guessName(skills, entry, fallback) {
  return skills.some((k) => k.name.startsWith(entry + '-'))
    ? entry
    : String(fallback || entry).replace(/[-_]skills?$/i, '');
}

function candidate(list, origin, fallbackName) {
  if (!list.length) throw new UserError('Nenhuma SKILL.md encontrada para formar um sistema.');
  const skills = list.map((c) => ({
    name: c.name,
    description: c.description,
    text: c.text,
    files: c.files,
    skipped: c.skipped || [],
    hasScripts: !!c.hasScripts,
  }));
  const entry = guessEntry(skills);
  return {
    name: guessName(skills, entry, fallbackName),
    description: skills.find((k) => k.name === entry)?.description || '',
    entry,
    skills,
    origin,
    tools: skills.some((k) => k.hasScripts),
  };
}

// A folder: every skill below it (a clone of the repository, a plugin folder).
function fromFolder(dir) {
  if (!fs.existsSync(dir) || !fs.statSync(dir).isDirectory()) throw new UserError('Escolha uma pasta.');
  const found = findSkills(dir, 6).slice(0, 60);
  const git = gitInfo(dir);
  const origin = {
    kind: 'folder',
    label: git?.remote ? git.remote.replace(/^https?:\/\/(www\.)?github\.com\//, '') : path.basename(dir),
    url: git?.remote || '',
    repo: git?.remote || '',
    commit: git?.commit || '',
    path: dir,
  };
  const list = found.map((f) => S.fromDir(path.dirname(f), { kind: 'folder', label: origin.label }));
  return candidate(list, origin, path.basename(git?.root || dir));
}

// Skills found among an AI's own (detect.cjs): their folders, together.
function fromDirs(dirs, { name, label, remote = '', commit = '' }) {
  const list = dirs.map((d) => S.fromDir(d, { kind: 'native', label }));
  return candidate(list, { kind: 'native', label, url: remote, repo: remote, commit, path: '' }, name);
}

// A GitHub link, read at the commit it points to now (so what is installed is exactly what was read).
async function fromGithub(url, net) {
  const loc = G.parseGithubUrl(url);
  if (!loc) throw new UserError('Link do GitHub não reconhecido. Use o endereço de um repositório ou pasta.');
  const info = await net.json('repos/' + loc.owner + '/' + loc.repo);
  const ref = loc.ref || info.default_branch || 'main';
  const commit = (await net.json('repos/' + loc.owner + '/' + loc.repo + '/commits/' + encodeURIComponent(ref))).sha;
  if (!/^[0-9a-f]{40}$/.test(commit || '')) throw new UserError('Não foi possível saber o commit desse link.');
  const pinned =
    'https://github.com/' + loc.owner + '/' + loc.repo + '/tree/' + commit + (loc.path ? '/' + loc.path : '');
  const { candidates } = await G.scanGithub(pinned, net);
  for (const c of candidates) if (c.fetch && c.files.length) c.files = await G.fetchFiles(c, net);
  const license = info.license?.spdx_id && info.license.spdx_id !== 'NOASSERTION' ? info.license.spdx_id : '';
  const repo = 'https://github.com/' + loc.owner + '/' + loc.repo;
  return candidate(
    candidates,
    { kind: 'github', label: loc.owner + '/' + loc.repo, url: pinned, repo, commit, path: loc.path, license },
    loc.repo
  );
}

module.exports = { gitInfo, guessEntry, guessName, mentionsOf, fromFolder, fromDirs, fromGithub };
