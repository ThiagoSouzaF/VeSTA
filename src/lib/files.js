// Pure logic of the project file viewer: extension -> language, syntax highlighting (highlight.js core with only the
// languages we register), file kinds for the tree icons, and the sandboxed document of the HTML preview.
import hljs from 'highlight.js/lib/core';
import javascript from 'highlight.js/lib/languages/javascript';
import typescript from 'highlight.js/lib/languages/typescript';
import json from 'highlight.js/lib/languages/json';
import css from 'highlight.js/lib/languages/css';
import scss from 'highlight.js/lib/languages/scss';
import xml from 'highlight.js/lib/languages/xml';
import markdown from 'highlight.js/lib/languages/markdown';
import python from 'highlight.js/lib/languages/python';
import go from 'highlight.js/lib/languages/go';
import java from 'highlight.js/lib/languages/java';
import c from 'highlight.js/lib/languages/c';
import cpp from 'highlight.js/lib/languages/cpp';
import csharp from 'highlight.js/lib/languages/csharp';
import rust from 'highlight.js/lib/languages/rust';
import bash from 'highlight.js/lib/languages/bash';
import powershell from 'highlight.js/lib/languages/powershell';
import yaml from 'highlight.js/lib/languages/yaml';
import ini from 'highlight.js/lib/languages/ini';
import sql from 'highlight.js/lib/languages/sql';
import dockerfile from 'highlight.js/lib/languages/dockerfile';
import php from 'highlight.js/lib/languages/php';
import ruby from 'highlight.js/lib/languages/ruby';
import kotlin from 'highlight.js/lib/languages/kotlin';
import swift from 'highlight.js/lib/languages/swift';
import lua from 'highlight.js/lib/languages/lua';
import diff from 'highlight.js/lib/languages/diff';

const LANGUAGES = {
  javascript,
  typescript,
  json,
  css,
  scss,
  xml,
  markdown,
  python,
  go,
  java,
  c,
  cpp,
  csharp,
  rust,
  bash,
  powershell,
  yaml,
  ini,
  sql,
  dockerfile,
  php,
  ruby,
  kotlin,
  swift,
  lua,
  diff,
};
for (const [name, def] of Object.entries(LANGUAGES)) hljs.registerLanguage(name, def);

const BY_EXT = {
  js: 'javascript',
  jsx: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  ts: 'typescript',
  tsx: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  json: 'json',
  jsonc: 'json',
  css: 'css',
  scss: 'scss',
  html: 'xml',
  htm: 'xml',
  xhtml: 'xml',
  xml: 'xml',
  svg: 'xml',
  md: 'markdown',
  markdown: 'markdown',
  py: 'python',
  go: 'go',
  java: 'java',
  c: 'c',
  h: 'c',
  cpp: 'cpp',
  cc: 'cpp',
  cxx: 'cpp',
  hpp: 'cpp',
  hh: 'cpp',
  cs: 'csharp',
  rs: 'rust',
  sh: 'bash',
  bash: 'bash',
  zsh: 'bash',
  ps1: 'powershell',
  psm1: 'powershell',
  psd1: 'powershell',
  yml: 'yaml',
  yaml: 'yaml',
  toml: 'ini',
  ini: 'ini',
  cfg: 'ini',
  conf: 'ini',
  env: 'ini',
  sql: 'sql',
  php: 'php',
  rb: 'ruby',
  kt: 'kotlin',
  kts: 'kotlin',
  swift: 'swift',
  lua: 'lua',
  diff: 'diff',
  patch: 'diff',
};
const BY_NAME = { dockerfile: 'dockerfile' };

const baseName = (p) =>
  String(p || '')
    .split(/[\\/]/)
    .pop();
const extOf = (name) => {
  const base = baseName(name).toLowerCase();
  const i = base.lastIndexOf('.');
  return i > 0 ? base.slice(i + 1) : '';
};

// Language of a file name, or null when it is shown as plain text.
export function languageOf(name) {
  const base = baseName(name).toLowerCase();
  return BY_NAME[base] || BY_EXT[extOf(base)] || null;
}

// 'markdown' | 'html' | null: the files that get a Prévia tab.
export function previewKind(name) {
  const ext = extOf(name);
  if (ext === 'md' || ext === 'markdown') return 'markdown';
  if (ext === 'html' || ext === 'htm') return 'html';
  return null;
}

const IMAGE = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'ico', 'bmp']);
const CONFIG = new Set(['json', 'jsonc', 'yml', 'yaml', 'toml', 'ini', 'cfg', 'conf', 'env']);
const DOC = new Set(['md', 'markdown', 'txt', 'rst']);
// Icon family of a tree entry: folder | code | config | doc | image | file.
export function fileKind(name, type = 'file') {
  if (type === 'dir') return 'folder';
  const ext = extOf(name);
  if (IMAGE.has(ext)) return 'image';
  if (CONFIG.has(ext)) return 'config';
  if (DOC.has(ext)) return 'doc';
  if (languageOf(name)) return 'code';
  return 'file';
}

export const escapeHtml = (s) =>
  String(s).replace(/[&<>"']/g, (ch) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]);

// HTML of the highlighted code. Always escaped: highlight.js escapes its own output, and anything it does not know
// goes through escapeHtml, so file text never reaches the DOM as markup.
export function highlightCode(text, language) {
  if (!language || !hljs.getLanguage(language)) return escapeHtml(text);
  try {
    return hljs.highlight(text, { language, ignoreIllegals: true }).value;
  } catch {
    return escapeHtml(text);
  }
}

export function formatSize(bytes) {
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(bytes < 10240 ? 1 : 0) + ' KB';
  return (bytes / 1024 / 1024).toFixed(1) + ' MB';
}

// Content-Security-Policy of the HTML preview: nothing loads from the network; inline scripts only when allowed.
export function previewCsp(scripts) {
  return [
    "default-src 'none'",
    'img-src data:',
    "style-src 'unsafe-inline'",
    scripts ? "script-src 'unsafe-inline'" : null,
    "base-uri 'none'",
    "form-action 'none'",
  ]
    .filter(Boolean)
    .join('; ');
}

// srcdoc of the preview iframe: our doctype and CSP meta come first, then the file as it is.
export function previewDocument(html, scripts) {
  return '<!doctype html><meta http-equiv="Content-Security-Policy" content="' + previewCsp(scripts) + '">' + html;
}

// sandbox attribute of the preview iframe. Never allow-same-origin.
export const previewSandbox = (scripts) => (scripts ? 'allow-scripts' : '');
