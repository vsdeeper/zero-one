import { describe, expect, it } from 'vitest';
import type { ProviderEntry, ProviderModel } from '@/types/provider';
import type { ChatPart } from './types';
import {
  appendAssistantPart,
  capOutput,
  closeAssistantParts,
  draftToAnswer,
  emptyQuestionDrafts,
  optionLetter,
  stripOptionPrefix,
  findProviderModel,
  listChatCascaderOptions,
  listChatModelOptions,
  listChatReasoningOptions,
  pickDefaultModelValue,
  toChatCascaderValue,
  pickDefaultReasoningTier,
  resolveChatReasoning,
} from './utils';

const flash = {
  id: 'deepseek-flash',
  displayName: 'Flash',
  contextWindow: 128000,
  maxOutputTokens: 8192,
  inputTypes: ['text'] as ProviderModel['inputTypes'],
  reasoningEnabled: true,
  reasoningLevels: [
    { tier: 'high' as const, apiValue: 'high' },
    { tier: 'off' as const, apiValue: 'off' },
  ],
};

const other = {
  ...flash,
  id: 'deepseek-v4-pro',
  displayName: 'Pro',
  reasoningEnabled: false,
};

const entries: ProviderEntry[] = [{ id: 'deepseek', models: [other, flash] }];

describe('agent utils', () => {
  it('摊平模型选项并默认选中 deepseek-flash', () => {
    const options = listChatModelOptions(entries);
    expect(options.map((item) => item.modelId)).toEqual(['deepseek-v4-pro', 'deepseek-flash']);
    expect(pickDefaultModelValue(options)).toBe('deepseek::deepseek-flash');
  });

  it('没有默认模型时回落第一项', () => {
    const options = listChatModelOptions([{ id: 'deepseek', models: [other] }]);
    expect(pickDefaultModelValue(options)).toBe('deepseek::deepseek-v4-pro');
    expect(pickDefaultModelValue([])).toBeUndefined();
  });

  it('按模型配置解析推理档位与目录基址', () => {
    expect(findProviderModel(entries, 'deepseek', 'deepseek-flash')?.displayName).toBe('Flash');
    expect(listChatReasoningOptions(flash).map((item) => item.value)).toEqual(['high', 'off']);
    expect(listChatReasoningOptions(other)).toEqual([]);
    expect(pickDefaultReasoningTier(listChatReasoningOptions(flash))).toBe('high');
    expect(listChatCascaderOptions(entries)).toEqual([
      { value: 'deepseek::deepseek-v4-pro', label: 'Pro', title: '' },
      {
        value: 'deepseek::deepseek-flash',
        label: 'Flash',
        title: '',
        children: [
          { value: 'high', label: 'high', title: '' },
          { value: 'off', label: 'off', title: '' },
        ],
      },
    ]);
    expect(toChatCascaderValue('deepseek::deepseek-flash', 'high')).toEqual([
      'deepseek::deepseek-flash',
      'high',
    ]);
    expect(toChatCascaderValue('deepseek::deepseek-v4-pro', undefined)).toEqual([
      'deepseek::deepseek-v4-pro',
    ]);
    expect(resolveChatReasoning(flash)).toEqual({
      reasoningEnabled: true,
      reasoningEffort: 'high',
    });
    expect(resolveChatReasoning(flash, 'off')).toEqual({
      reasoningEnabled: false,
      reasoningEffort: null,
    });
    expect(resolveChatReasoning(other)).toEqual({
      reasoningEnabled: false,
      reasoningEffort: null,
    });
    expect(
      resolveChatReasoning({
        ...flash,
        reasoningLevels: [],
      }),
    ).toEqual({
      reasoningEnabled: true,
      reasoningEffort: null,
    });
  });

  it('同类增量留在当前段，类型切换时新开一段', () => {
    const first = appendAssistantPart([], 'reasoning', '先看', 1000);
    const joined = appendAssistantPart(first, 'reasoning', '结构', 1200);
    expect(joined).toHaveLength(1);
    expect(joined[0]?.text).toBe('先看结构');

    const switched = appendAssistantPart(joined, 'text', '中间', 2000);
    expect(switched.map((part) => part.kind)).toEqual(['reasoning', 'text']);
    expect(switched[0]?.endedAt).toBe(2000);
    expect(appendAssistantPart(switched, 'text', '', 2100)).toBe(switched);
  });

  it('去掉选项前的序号前缀', () => {
    expect(stripOptionPrefix('A: 简历模板')).toBe('简历模板');
    expect(stripOptionPrefix('B. 简历样本')).toBe('简历样本');
    expect(stripOptionPrefix('简历模板')).toBe('简历模板');
    expect(stripOptionPrefix('A/B 测试')).toBe('A/B 测试');
  });

  it('选项字母、空草稿和提交作答', () => {
    expect(optionLetter(0)).toBe('A');
    expect(optionLetter(2)).toBe('C');
    expect(
      emptyQuestionDrafts([
        { question: '选哪个', options: [], multiSelect: false },
        { question: '哪些', options: [], multiSelect: true },
      ]),
    ).toEqual([
      { selected: [], otherSelected: false, otherText: '', skipped: false },
      { selected: [], otherSelected: false, otherText: '', skipped: false },
    ]);
    expect(
      draftToAnswer(
        { selected: [1], otherSelected: true, otherText: '  补充  ', skipped: false },
        0,
      ),
    ).toEqual({ questionIndex: 0, selected: [1], other: '补充', skipped: false });
    expect(
      draftToAnswer({ selected: [0], otherSelected: true, otherText: '补充', skipped: true }, 1),
    ).toEqual({ questionIndex: 1, selected: [], other: null, skipped: true });
    expect(capOutput('abcdef', 4)).toBe('cdef');
    expect(capOutput('abc', 4)).toBe('abc');
  });

  it('结束时补上最后一段用时', () => {
    const open: ChatPart[] = [
      { id: 'r1', kind: 'reasoning', text: '想', startedAt: 0, endedAt: null },
    ];
    const closed = closeAssistantParts(open, 2400);
    expect(closed[0]?.endedAt).toBe(2400);
    expect(closeAssistantParts(closed, 3000)).toBe(closed);
    expect(closeAssistantParts([], 1)).toEqual([]);
  });
});
