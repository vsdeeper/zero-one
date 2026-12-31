import { describe, expect, it } from 'vitest';
import type { ChatPart } from '../../../../types';
import { formatElapsed, formatThinkTitle, hasAnswerBody, isProcessPart } from './utils';

describe('AssistantContent utils', () => {
  it('耗时按毫秒、秒、分钟、小时逐级进位', () => {
    const text = (ms: number) => {
      const { duration, unit } = formatElapsed(ms);
      return `${duration}${unit}`;
    };
    expect(text(-5)).toBe('0毫秒');
    expect(text(284)).toBe('284毫秒');
    expect(text(1000)).toBe('1秒');
    expect(text(5300)).toBe('5秒');
    expect(text(59_600)).toBe('1分钟');
    expect(text(90_000)).toBe('2分钟');
    expect(text(3_600_000)).toBe('1小时');
    expect(text(5_400_000)).toBe('2小时');
  });

  it('按用时生成思考标题', () => {
    const open: ChatPart = {
      id: 'r1',
      kind: 'reasoning',
      text: '想',
      startedAt: 0,
      endedAt: null,
    };
    const closed: ChatPart = { ...open, endedAt: 2400 };
    expect(formatThinkTitle(open, 2400)).toBe('思考了 2秒');
    expect(formatThinkTitle(closed, 9000)).toBe('思考了 2秒');
  });

  it('工具调用之前和之间的正文属于过程，最后一次工具调用之后的正文属于答复', () => {
    const parts: ChatPart[] = [
      {
        id: 't1',
        kind: 'text',
        text: '我会先读取工作区的目录结构和关键文件。',
        startedAt: 0,
        endedAt: 1,
      },
      {
        id: 'tool1',
        kind: 'tool',
        text: '',
        startedAt: 1,
        endedAt: 2,
        callId: 'c1',
        name: 'list_dir',
      },
      { id: 't2', kind: 'text', text: '继续读取文件', startedAt: 2, endedAt: 3 },
      {
        id: 'tool2',
        kind: 'tool',
        text: '',
        startedAt: 3,
        endedAt: 4,
        callId: 'c2',
        name: 'read_file',
      },
      { id: 'r1', kind: 'reasoning', text: '整理', startedAt: 4, endedAt: 5 },
      { id: 't3', kind: 'text', text: '项目概览：ai-profile', startedAt: 5, endedAt: 6 },
    ];

    expect(parts.map((_, index) => isProcessPart(parts, index))).toEqual([
      true,
      true,
      true,
      true,
      true,
      false,
    ]);
  });

  it('只有思考穿插时，正文仍属于答复', () => {
    const parts: ChatPart[] = [
      { id: 'r1', kind: 'reasoning', text: '先看结构', startedAt: 0, endedAt: 1 },
      { id: 't1', kind: 'text', text: '中间结论', startedAt: 1, endedAt: 2 },
      { id: 'r2', kind: 'reasoning', text: '再核对细节', startedAt: 2, endedAt: 3 },
      { id: 't2', kind: 'text', text: '最终答复', startedAt: 3, endedAt: 4 },
    ];

    expect(parts.map((_, index) => isProcessPart(parts, index))).toEqual([
      true,
      false,
      true,
      false,
    ]);
  });

  it('最后过程段之后出现非空正文才算答复开始', () => {
    const thinking: ChatPart[] = [
      { id: 'r1', kind: 'reasoning', text: '先想一下', startedAt: 0, endedAt: 1 },
    ];
    const emptyAnswer: ChatPart[] = [
      ...thinking,
      { id: 't1', kind: 'text', text: '   ', startedAt: 1, endedAt: null },
    ];
    const answer: ChatPart[] = [
      ...thinking,
      { id: 't1', kind: 'text', text: '答复正文', startedAt: 1, endedAt: 2 },
    ];
    const processText: ChatPart[] = [
      { id: 't0', kind: 'text', text: '我会先读取目录。', startedAt: 0, endedAt: 1 },
      {
        id: 'tool1',
        kind: 'tool',
        text: '',
        startedAt: 1,
        endedAt: 2,
        callId: 'c1',
        name: 'list_dir',
      },
    ];

    expect(hasAnswerBody(thinking)).toBe(false);
    expect(hasAnswerBody(emptyAnswer)).toBe(false);
    expect(hasAnswerBody(answer)).toBe(true);
    expect(hasAnswerBody(processText)).toBe(false);
  });
});
