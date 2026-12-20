import { readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

import ts from 'typescript';
import { describe, expect, it } from 'vitest';

const ROOT = resolve(process.cwd(), '../..');
const RUST = join(ROOT, 'app/src-tauri/src');
const BRIDGE = join(ROOT, 'app/ui/src/bridge.ts');

function camel(name: string): string {
  return name.replace(/_([a-z])/g, (_, letter: string) => letter.toUpperCase());
}

function rustSources(): Array<{ name: string; text: string }> {
  return readdirSync(RUST)
    .filter((name) => name.endsWith('.rs'))
    .map((name) => ({ name, text: readFileSync(join(RUST, name), 'utf8') }));
}

function topLevelParts(text: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index];
    if (character === '<' || character === '(' || character === '[') depth += 1;
    else if (character === '>' || character === ')' || character === ']') depth -= 1;
    else if (character === ',' && depth === 0) {
      parts.push(text.slice(start, index));
      start = index + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((part) => part.trim()).filter(Boolean);
}

function commandNames(): Map<string, string[]> {
  const commands = new Map<string, string[]>();
  for (const { text } of rustSources()) {
    const regex =
      /#\[tauri::command\]\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)\s*\(([\s\S]*?)\)\s*(?:->|\{)/g;
    for (const match of text.matchAll(regex)) {
      const params = topLevelParts(match[2])
        .map((part) => part.split(':')[0].trim())
        .filter((name) => name !== 'app' && name !== 'state' && name !== 'window');
      commands.set(match[1], params);
    }
  }
  return commands;
}

function handlerNames(): string[] {
  const lib = readFileSync(join(RUST, 'lib.rs'), 'utf8');
  const match = /generate_handler!\[([\s\S]*?)\]/.exec(lib);
  if (!match) throw new Error('generate_handler! not found');
  return match[1]
    .split(',')
    .map((part) => part.trim())
    .filter(Boolean)
    .map((path) => path.split('::').pop() ?? path);
}

function invokes(): Array<{ name: string; keys: string[] }> {
  const calls: Array<{ name: string; keys: string[] }> = [];
  for (const path of [BRIDGE, join(ROOT, 'app/ui/src/App.tsx')]) {
    const source = ts.createSourceFile(
      path,
      readFileSync(path, 'utf8'),
      ts.ScriptTarget.Latest,
      true,
      ts.ScriptKind.TSX,
    );
    function walk(node: ts.Node) {
      if (
        ts.isCallExpression(node) &&
        ts.isIdentifier(node.expression) &&
        node.expression.text === 'invoke' &&
        node.arguments.length >= 1 &&
        ts.isStringLiteral(node.arguments[0])
      ) {
        const name = node.arguments[0].text;
        const keys =
          node.arguments[1] && ts.isObjectLiteralExpression(node.arguments[1])
            ? node.arguments[1].properties
                .filter(
                  (property): property is ts.ShorthandPropertyAssignment | ts.PropertyAssignment =>
                    ts.isShorthandPropertyAssignment(property) || ts.isPropertyAssignment(property),
                )
                .map((property) => property.name.getText())
            : [];
        calls.push({ name, keys });
      }
      ts.forEachChild(node, walk);
    }
    walk(source);
  }
  return calls;
}

describe('Tauri command boundary', () => {
  it('registers every command once and only commands', () => {
    const handlers = handlerNames();
    const commands = commandNames();
    expect(handlers.length).toBeGreaterThan(35);
    expect(new Set(handlers).size).toBe(handlers.length);
    for (const [name] of commands) {
      expect(handlers, `${name} is missing from generate_handler!`).toContain(name);
    }
    for (const handler of handlers) {
      expect(commands.has(handler), `${handler} has no #[tauri::command]`).toBe(true);
    }
  });

  it('filters silence progress and prompt channels by job id and unlistens in finally', () => {
    const source = readFileSync(BRIDGE, 'utf8');
    const rust = rustSources()
      .map((entry) => entry.text)
      .join('\n');
    expect(rust).toContain('"silence-progress"');
    expect(rust).toContain('"silence-prompt"');
    expect(source).toContain("listen<RunProgressInfo>('silence-progress'");
    expect(source).toContain("listen<{ jobId: string; prompt: import('./types').MemoryPrompt }>(");
    const start = source.indexOf("listen<RunProgressInfo>('silence-progress'");
    const finish = source.indexOf('unlistenProgress?.();', start);
    expect(finish).toBeGreaterThan(start);
    expect(source.indexOf('finally', start)).toBeLessThan(finish);
    expect(source.indexOf('event.payload.jobId !== jobId')).toBeGreaterThan(start);
  });

  it('matches every UI invoke name and camelCase argument to the Rust command', () => {
    const commands = commandNames();
    for (const call of invokes()) {
      const params = commands.get(call.name);
      expect(params, `UI invokes unknown command ${call.name}`).toBeDefined();
      const expected = new Set((params ?? []).map(camel));
      for (const key of call.keys) {
        expect(expected.has(key), `${call.name} sends unexpected argument ${key}`).toBe(true);
      }
      for (const argument of expected) {
        expect(call.keys, `${call.name} must send ${argument}`).toContain(argument);
      }
    }
  });

  it('filters both progress channels by id and unlistens in finally', () => {
    const source = readFileSync(BRIDGE, 'utf8');
    const rust = rustSources().map((entry) => entry.text).join('\n');
    for (const channel of ['transcribe-progress', 'pack-progress', 'bridge-event']) {
      const emitted = rust.includes(`emit("${channel}"`) || rust.includes(`emit(\\"${channel}\\"`);
      expect(emitted, `Rust never emits ${channel}`).toBe(true);
    }
    expect(source).toContain("listen<ProgressInfo>('transcribe-progress'");
    expect(source).toContain("listen<ProgressInfo>('pack-progress'");
    expect(source).toContain("listen('bridge-event'");
    expect(source).toContain('event.payload.jobId !== request.jobId');
    expect(source).toContain('event.payload.packId !== id');
    const transcribe = source.slice(source.indexOf("listen<ProgressInfo>('transcribe-progress'"));
    expect(transcribe.indexOf('unlisten()')).toBeGreaterThan(transcribe.indexOf('finally'));
    const pack = source.slice(source.indexOf("listen<ProgressInfo>('pack-progress'"));
    expect(pack.indexOf('unlisten()')).toBeGreaterThan(pack.indexOf('finally'));
  });
});
