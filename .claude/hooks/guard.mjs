// PreToolUse guard for two rules of CLAUDE.md. `guard.mjs edit`: no Edit/Write into the decompiled Java, the game's
// files or the isolated profile. `guard.mjs commit`: no `git commit` while such files (or profile-port/) are staged.
// Exit 2 blocks the call and shows stderr to the agent. It reads the tool's own input only: a shell command that writes
// into these folders is not seen by `edit`.
import { execFileSync } from 'node:child_process';
import { realpathSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

function block(message) {
  process.stderr.write(message + '\n');
  process.exit(2);
}

// The real path, also for a file that does not exist yet (worktrees reach decompiled/ and profile/ through symlinks).
function real(p) {
  try {
    return realpathSync.native(p);
  } catch {
    const parent = path.dirname(p);
    return parent === p ? p : path.join(real(parent), path.basename(p));
  }
}

function inside(dir, file) {
  const r = path.relative(dir.toLowerCase(), file.toLowerCase());
  return r !== '' && !r.startsWith('..') && !path.isAbsolute(r) ? r.split(path.sep) : null;
}

function checkEdit(input) {
  const target = input.tool_input?.file_path ?? input.tool_input?.notebook_path;
  if (!target) return;
  const file = real(path.resolve(input.cwd ?? repo, target));
  const game = real(path.dirname(repo));
  const parts = inside(game, file);
  if (!parts) return;
  // the repo and its worktrees (../zomboid-rs-<name>) are checked from their own top folder
  const ours = parts[0] === path.basename(repo).toLowerCase() || parts[0].startsWith('zomboid-rs-');
  const top = ours ? parts[1] : parts[0];
  const readOnly = ours
    ? /^(decompiled(-.*)?|profile|media)$/.test(top ?? '')
    : top === 'media' || top === 'projectzomboid.jar';
  if (readOnly) {
    block(`Blocked: ${file} is read-only here (CLAUDE.md: the decompiled Java, the game's files and profile/ are never edited). Change the Rust port, or ask the user.`);
  }
}

function checkCommit(input) {
  const command = input.tool_input?.command ?? '';
  if (!/\bgit\b[^;&|\n]*\scommit\b/.test(command)) return;
  const dir = command.match(/\bgit\s+-C\s+(?:"([^"]+)"|'([^']+)'|(\S+))/);
  const cwd = path.resolve(input.cwd ?? repo, dir ? (dir[1] ?? dir[2] ?? dir[3]) : '.');
  const staged = execFileSync('git', ['diff', '--cached', '--name-only', '--diff-filter=d', '-z'], { cwd, encoding: 'utf8' });
  const bad = staged
    .split('\0')
    .filter((f) => /^(decompiled(-[^/]*)?|profile|profile-port|media|target)\//.test(f) || /\.jar$/i.test(f));
  if (bad.length > 0) {
    block(`Blocked: staged files that must never be committed (CLAUDE.md): ${bad.slice(0, 5).join(', ')}${bad.length > 5 ? ` and ${bad.length - 5} more` : ''}. Unstage them with git restore --staged.`);
  }
}

let text = '';
for await (const chunk of process.stdin) text += chunk;
const input = JSON.parse(text);
if (process.argv[2] === 'edit') checkEdit(input);
else checkCommit(input);
