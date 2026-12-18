import { dirname, join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import {
  parseRuleSource,
  renderClaudeRule,
  renderCursorRule,
  writeRuleOutputs,
} from './render-agent-rules.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

const scoped = `---
description: 页面表单用 antd Form
alwaysApply: false
paths:
  - "src/**/*.tsx"
  - "src/lib/theme/**"
---

# 表单组件

用 Form。
`;

describe('parseRuleSource', () => {
  it('读出描述、开关和路径，正文不含文件头', () => {
    expect(parseRuleSource(scoped, 'antd-form.md')).toEqual({
      description: '页面表单用 antd Form',
      alwaysApply: false,
      paths: ['src/**/*.tsx', 'src/lib/theme/**'],
      body: '# 表单组件\n\n用 Form。\n',
    });
  });

  it('花括号里的逗号留在同一条路径里', () => {
    const text = `---
description: antd hooks
alwaysApply: false
paths:
  - "src/**/*.{ts,tsx}"
---

# 标题
`;
    expect(parseRuleSource(text).paths).toEqual(['src/**/*.{ts,tsx}']);
  });

  it('alwaysApply 为 true 时不能再写 paths', () => {
    const text = `---
description: 总是生效
alwaysApply: true
paths:
  - "src/**/*.ts"
---

# 标题
`;
    expect(() => parseRuleSource(text, 'always.md')).toThrow(/不能写 paths/);
  });

  it('alwaysApply 为 false 时必须写 paths', () => {
    const text = `---
description: 缺路径
alwaysApply: false
---

# 标题
`;
    expect(() => parseRuleSource(text, 'manual.md')).toThrow(/必须写 paths/);
  });
});

describe('renderCursorRule', () => {
  it('把 paths 拼成 globs，文件头不带 paths', () => {
    const rendered = renderCursorRule(parseRuleSource(scoped));
    expect(rendered).toBe(`---
description: 页面表单用 antd Form
globs: src/**/*.tsx,src/lib/theme/**
alwaysApply: false
---

# 表单组件

用 Form。
`);
    expect(rendered).not.toContain('paths:');
  });

  it('每次都加载时不写 globs', () => {
    const rendered = renderCursorRule(
      parseRuleSource(`---
description: 总是生效
alwaysApply: true
---

# 标题
`),
    );
    expect(rendered).toBe(`---
description: 总是生效
alwaysApply: true
---

# 标题
`);
    expect(rendered).not.toContain('globs:');
  });
});

describe('renderClaudeRule', () => {
  it('只保留 paths，正文与源文件相同', () => {
    const rule = parseRuleSource(scoped);
    const rendered = renderClaudeRule(rule);
    expect(rendered).toBe(`---
paths:
  - "src/**/*.tsx"
  - "src/lib/theme/**"
---

# 表单组件

用 Form。
`);
    expect(rendered).not.toContain('description:');
    expect(rendered).not.toContain('alwaysApply:');
    expect(rendered).toContain(rule.body);
  });

  it('每次都加载时不写文件头', () => {
    const rendered = renderClaudeRule(
      parseRuleSource(`---
description: 总是生效
alwaysApply: true
---

# 标题
`),
    );
    expect(rendered).toBe('# 标题\n');
  });
});

describe('writeRuleOutputs', () => {
  it('仓库里的 agent-rules 都能解析并写出', () => {
    const { count } = writeRuleOutputs(root);
    expect(count).toBeGreaterThan(0);
  });
});
