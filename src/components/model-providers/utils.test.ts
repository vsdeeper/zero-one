import { describe, expect, it } from 'vitest';
import {
  buildProviderModelFromListed,
  createBlankProviderModel,
  createDefaultReasoningLevels,
  mapEffortLevelsToReasoning,
  normalizeProviderModel,
  resolveReasoningApiValue,
} from './utils';

describe('providers utils', () => {
  it('手动添加的空模型不预填回落默认值', () => {
    expect(createBlankProviderModel()).toEqual({
      id: '',
      displayName: '',
      contextWindow: null,
      maxOutputTokens: null,
      inputTypes: ['text'],
      reasoningEnabled: false,
      reasoningLevels: [],
    });
  });

  it('开启推理默认只展示低中高三档', () => {
    const first = createDefaultReasoningLevels();
    const second = createDefaultReasoningLevels();
    expect(first).toEqual([
      { tier: 'low', apiValue: 'low' },
      { tier: 'medium', apiValue: 'medium' },
      { tier: 'high', apiValue: 'high' },
    ]);
    expect(first).not.toBe(second);
    first[0].apiValue = 'changed';
    expect(second[0].apiValue).toBe('low');
  });

  it('DeepSeek 默认三档使用映射后的 apiValue', () => {
    const levels = createDefaultReasoningLevels('deepseek');
    expect(levels).toEqual([
      { tier: 'low', apiValue: 'low' },
      { tier: 'medium', apiValue: 'high' },
      { tier: 'high', apiValue: 'high' },
    ]);
    expect(resolveReasoningApiValue('medium', 'deepseek')).toBe('high');
    expect(resolveReasoningApiValue('medium')).toBe('medium');
  });

  it('effort 档位预填含 off 且不开启开关', () => {
    const levels = mapEffortLevelsToReasoning(['low', 'high', 'max']);
    expect(levels.at(-1)).toEqual({ tier: 'off', apiValue: 'off' });
    expect(levels.map((item) => item.tier)).toContain('low');

    const model = buildProviderModelFromListed(
      {
        id: 'deepseek-flash',
        name: 'Flash',
        contextWindow: 1048576,
        maxOutputTokens: 8192,
        inputModalities: ['text', 'image'],
        effortSupportedLevels: ['low', 'high'],
      },
      'deepseek',
    );
    expect(model.reasoningEnabled).toBe(false);
    expect(model.displayName).toBe('Flash');
    expect(model.inputTypes).toEqual(['text', 'image']);
    expect(model.reasoningLevels).toEqual([
      { tier: 'minimal', apiValue: 'low' },
      { tier: 'low', apiValue: 'low' },
      { tier: 'medium', apiValue: 'high' },
      { tier: 'high', apiValue: 'high' },
      { tier: 'xhigh', apiValue: 'high' },
      { tier: 'off', apiValue: 'off' },
    ]);
  });

  it('无元数据时回落 id 与文本输入', () => {
    const model = buildProviderModelFromListed({ id: 'custom-x' }, 'deepseek');
    expect(model.displayName).toBe('custom-x');
    expect(model.inputTypes).toEqual(['text']);
    expect(model.reasoningEnabled).toBe(false);
  });

  it('缺 reasoningLevels 时补空数组', () => {
    expect(
      normalizeProviderModel({
        id: 'm1',
        displayName: 'M1',
        contextWindow: 1,
        maxOutputTokens: 2,
        inputTypes: ['text'],
        reasoningEnabled: false,
      }),
    ).toEqual({
      id: 'm1',
      displayName: 'M1',
      contextWindow: 1,
      maxOutputTokens: 2,
      inputTypes: ['text'],
      reasoningEnabled: false,
      reasoningLevels: [],
    });
  });
});
