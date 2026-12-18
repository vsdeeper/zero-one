import { readdirSync, readFileSync } from 'fs';
import { dirname, join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const apiDir = join(root, 'src', 'lib', 'api');

function read(path) {
  return readFileSync(path, 'utf8');
}

/** 取 `generate_handler![ ... ]` 中注册的命令标识符 */
function rustHandlers() {
  const source = read(join(root, 'src-tauri', 'src', 'lib.rs'));
  const block = /generate_handler!\[([\s\S]*?)\]/.exec(source);
  if (!block) throw new Error('lib.rs 中未找到 generate_handler![...]');
  return block[1]
    .split(',')
    .map((name) => name.trim())
    .filter(Boolean);
}

/** 取前端 `Command` 常量表：键名与命令字符串 */
function frontendCommands() {
  const source = read(join(apiDir, 'ipc.ts'));
  const block = /export const Command = \{([\s\S]*?)\} as const;/.exec(source);
  if (!block) throw new Error('ipc.ts 中未找到 Command 常量表');
  return [...block[1].matchAll(/(\w+):\s*'([a-z0-9_]+)'/g)].map((m) => ({
    key: m[1],
    name: m[2],
  }));
}

function apiSources() {
  return readdirSync(apiDir)
    .filter((file) => file.endsWith('.ts') && !file.endsWith('.test.ts') && file !== 'ipc.ts')
    .map((file) => read(join(apiDir, file)));
}

describe('IPC 命令契约', () => {
  const handlers = rustHandlers();
  const commands = frontendCommands();
  const names = commands.map((c) => c.name);

  it('能解析出命令清单', () => {
    expect(handlers.length).toBeGreaterThan(0);
    expect(commands.length).toBeGreaterThan(0);
  });

  it('Rust 注册的命令与前端 Command 完全一致', () => {
    const onlyFrontend = names.filter((n) => !handlers.includes(n)).sort();
    const onlyRust = handlers.filter((h) => !names.includes(h)).sort();
    expect({ onlyFrontend, onlyRust }).toEqual({ onlyFrontend: [], onlyRust: [] });
  });

  it('两侧都没有重复命令名', () => {
    expect(new Set(handlers).size).toBe(handlers.length);
    expect(new Set(names).size).toBe(names.length);
  });

  it('每个 Command 都被 src/lib/api 的封装引用', () => {
    const sources = apiSources().join('\n');
    const unused = commands.filter((c) => !sources.includes(`Command.${c.key}`)).map((c) => c.key);
    expect(unused).toEqual([]);
  });
});
