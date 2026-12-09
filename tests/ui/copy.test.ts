import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

import ts from 'typescript';
import { describe, expect, it } from 'vitest';

// Vitest runs with `app/ui` as the working directory for this workspace.
const ROOT = resolve(process.cwd(), '../..');
const ROOTS = ['app/ui/src/screens', 'app/ui/src/components', 'app/ui/src/ui'].map((path) =>
  join(ROOT, path),
);
const COPY_ATTRS = new Set(['title', 'label', 'help', 'placeholder', 'aria-label', 'alt']);
const COPY_PROPS = new Set(['label', 'title', 'description', 'help', 'message']);
const KEY_CALLS = new Set(['stateCopy']);
const NOTICE_CALLS = new Set([
  'notify',
  'confirm',
  'setNote',
  'setError',
  'setSaveError',
  'setImportError',
  'setFlowError',
  'setTranscribeError',
]);
const TECHNICAL_ATTRS = new Set([
  'className',
  'style',
  'kind',
  'variant',
  'size',
  'type',
  'id',
  'htmlFor',
  'role',
  'name',
  'value',
  'key',
  'data-testid',
]);

function sourceFiles(): string[] {
  const files: string[] = [join(ROOT, 'app/ui/src/App.tsx')];
  for (const root of ROOTS) {
    for (const name of readdirSync(root)) {
      if (name.endsWith('.tsx')) files.push(join(root, name));
    }
  }
  return files;
}

function hasLetters(text: string): boolean {
  return /[A-Za-z]/.test(text);
}

function nearestJsxAttribute(node: ts.Node): ts.JsxAttribute | null {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isJsxAttribute(current)) return current;
    if (ts.isJsxElement(current) || ts.isJsxSelfClosingElement(current) || ts.isFunctionLike(current)) {
      return null;
    }
    current = current.parent;
  }
  return null;
}

function isComparison(node: ts.Node): boolean {
  const parent = node.parent;
  return (
    ts.isBinaryExpression(parent) &&
    [ts.SyntaxKind.EqualsEqualsToken, ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken, ts.SyntaxKind.ExclamationEqualsEqualsToken].includes(
      parent.operatorToken.kind,
    )
  );
}

function nearestCall(node: ts.Node): ts.CallExpression | null {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isCallExpression(current)) return current;
    if (ts.isJsxExpression(current) || ts.isFunctionLike(current)) return null;
    current = current.parent;
  }
  return null;
}

function callName(call: ts.CallExpression): string | null {
  if (ts.isIdentifier(call.expression)) return call.expression.text;
  if (ts.isPropertyAccessExpression(call.expression)) return call.expression.name.text;
  return null;
}

function inJsxExpression(node: ts.Node): boolean {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isJsxExpression(current)) return true;
    if (ts.isJsxAttribute(current) || ts.isFunctionLike(current)) return false;
    current = current.parent;
  }
  return false;
}

function audit(file: string): string[] {
  const source = ts.createSourceFile(
    file,
    readFileSync(file, 'utf8'),
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TSX,
  );
  const problems: string[] = [];
  const report = (node: ts.Node, text: string, kind: string) => {
    const { line } = source.getLineAndCharacterOfPosition(node.getStart(source));
    problems.push(`${relative(ROOT, file)}:${line + 1} ${kind}: ${JSON.stringify(text)}`);
  };

  function walk(node: ts.Node) {
    if (ts.isJsxText(node)) {
      const text = node.getText(source).replace(/\s+/g, ' ').trim();
      if (hasLetters(text)) report(node, text, 'raw JSX text');
    }

    if (ts.isJsxAttribute(node) && node.initializer && ts.isStringLiteral(node.initializer)) {
      const name = node.name.getText();
      const text = node.initializer.text;
      if (COPY_ATTRS.has(name) && hasLetters(text) && text.trim().length > 1) {
        report(node.initializer, text, `attribute ${name}`);
      }
    }

    if (ts.isStringLiteral(node) && hasLetters(node.text) && node.text.length > 2) {
      const text = node.text;
      const call = nearestCall(node);
      if (call) {
        const name = callName(call);
        const firstArgument = call.arguments[0] === node;
        if (name && NOTICE_CALLS.has(name) && (name !== 'notify' || firstArgument)) {
          report(node, text, `call ${name}`);
        }
      }
      if (ts.isPropertyAssignment(node.parent) && ts.isIdentifier(node.parent.name)) {
        if (COPY_PROPS.has(node.parent.name.text)) {
          report(node, text, `property ${node.parent.name.text}`);
        }
      }
      const keyCall = nearestCall(node);
      const isKey = keyCall && KEY_CALLS.has(callName(keyCall) ?? '');
      if (
        inJsxExpression(node) &&
        !isComparison(node) &&
        !isKey &&
        text.length > 2 &&
        (text.includes(' ') || /[A-Z]/.test(text))
      ) {
        const attribute = nearestJsxAttribute(node);
        if (!attribute || !TECHNICAL_ATTRS.has(attribute.name.getText())) {
          report(node, text, 'JSX expression string');
        }
      }
    }

    ts.forEachChild(node, walk);
  }
  walk(source);
  return problems;
}

describe('screen copy', () => {
  it('keeps user-facing copy in strings.ts', () => {
    const problems = sourceFiles().flatMap(audit);
    expect(problems, problems.join('\n')).toEqual([]);
  });
});
