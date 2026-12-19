import { describe, expect, it } from 'vitest';
import { MAX_TOKEN_K } from './constants';
import {
  buildProviderModelFromListed,
  createBlankProviderModel,
  createDefaultReasoningLevels,
  kToTokens,
  listSelectableReasoningTiers,
  mapEffortLevelsToReasoning,
  normalizeProviderModel,
  refreshListedTokenLimits,
  resolveReasoningApiValue,
  resolveTokenInputMaxK,
  tokensToK,
  withOffLevelFirst,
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

  it('effort 档位只预填接口实际返回的项并附 off', () => {
    const levels = mapEffortLevelsToReasoning(['low', 'high', 'max']);
    expect(levels).toEqual([
      { tier: 'off', apiValue: 'off' },
      { tier: 'low', apiValue: 'low' },
      { tier: 'high', apiValue: 'high' },
      { tier: 'max', apiValue: 'max' },
    ]);
    expect(listSelectableReasoningTiers(['low', 'high', 'max'])).toEqual([
      'off',
      'low',
      'high',
      'max',
    ]);
    expect(listSelectableReasoningTiers(null)).toEqual([
      'off',
      'minimal',
      'low',
      'medium',
      'high',
      'xhigh',
      'max',
      'ultra',
    ]);
    expect(mapEffortLevelsToReasoning([' HIGH ', 'high', 'nope', 'off'])).toEqual([
      { tier: 'off', apiValue: 'off' },
      { tier: 'high', apiValue: 'high' },
    ]);
    expect(listSelectableReasoningTiers(['HIGH', 'nope'])).toEqual(['off', 'high']);
    expect(withOffLevelFirst(undefined)).toEqual([]);
    expect(withOffLevelFirst([{ tier: 'off', apiValue: 'off' }])).toEqual([
      { tier: 'off', apiValue: 'off' },
    ]);

    const model = buildProviderModelFromListed(
      {
        id: 'deepseek-flash',
        name: 'Flash',
        contextWindow: 1048576,
        maxOutputTokens: 8192,
        inputModalities: ['text', 'image'],
        effortSupportedLevels: ['low', 'high', 'max'],
      },
      'deepseek',
    );
    expect(model.reasoningEnabled).toBe(false);
    expect(model.displayName).toBe('Flash');
    expect(model.contextWindow).toBe(1048576);
    expect(model.maxOutputTokens).toBe(8192);
    expect(model.listedContextWindow).toBe(1048576);
    expect(model.listedMaxOutputTokens).toBe(8192);
    expect(model.inputTypes).toEqual(['text', 'image']);
    expect(model.effortSupportedLevels).toEqual(['low', 'high', 'max']);
    expect(model.reasoningLevels).toEqual([
      { tier: 'off', apiValue: 'off' },
      { tier: 'low', apiValue: 'low' },
      { tier: 'high', apiValue: 'high' },
      { tier: 'max', apiValue: 'max' },
    ]);
  });

  it('无元数据时回落 id 与文本输入', () => {
    const model = buildProviderModelFromListed({ id: 'custom-x' }, 'deepseek');
    expect(model.displayName).toBe('custom-x');
    expect(model.inputTypes).toEqual(['text']);
    expect(model.reasoningEnabled).toBe(false);
    expect(model.effortSupportedLevels).toBeNull();
    expect(model.reasoningLevels).toEqual([]);
    expect(model.contextWindow).toBe(128000);
    expect(model.maxOutputTokens).toBe(8192);
    expect(model.listedContextWindow).toBeUndefined();
    expect(model.listedMaxOutputTokens).toBeUndefined();
  });

  it('K 与 token 按 1024 互换，输入上限优先用接口值', () => {
    expect(tokensToK(65536)).toBe(64);
    expect(tokensToK(8192)).toBe(8);
    expect(tokensToK(null)).toBeNull();
    expect(kToTokens(64)).toBe(65536);
    expect(kToTokens(8)).toBe(8192);
    expect(kToTokens(null)).toBeNull();
    expect(resolveTokenInputMaxK(393216)).toBe(384);
    expect(resolveTokenInputMaxK(null)).toBe(MAX_TOKEN_K);
    expect(resolveTokenInputMaxK(1000)).toBe(MAX_TOKEN_K);
  });

  it('再次拉取时刷新接口上限并夹住超出的当前值', () => {
    expect(
      refreshListedTokenLimits(
        {
          id: 'deepseek-chat',
          displayName: 'Chat',
          contextWindow: 131072,
          maxOutputTokens: 16384,
          inputTypes: ['text'],
          reasoningEnabled: false,
          reasoningLevels: [],
        },
        { id: 'deepseek-chat', contextWindow: 65536, maxOutputTokens: 8192 },
      ),
    ).toMatchObject({
      contextWindow: 65536,
      maxOutputTokens: 8192,
      listedContextWindow: 65536,
      listedMaxOutputTokens: 8192,
    });
  });

  it('缺 reasoningLevels 时补空数组', () => {
    expect(
      normalizeProviderModel({
        id: 'm1',
        displayName: 'M1',
        contextWindow: 1024,
        maxOutputTokens: 2048,
        inputTypes: ['text'],
        reasoningEnabled: false,
      }),
    ).toEqual({
      id: 'm1',
      displayName: 'M1',
      contextWindow: 1024,
      maxOutputTokens: 2048,
      inputTypes: ['text'],
      reasoningEnabled: false,
      reasoningLevels: [],
    });
    expect(
      normalizeProviderModel({
        id: 'm1',
        displayName: 'M1',
        contextWindow: 1024,
        maxOutputTokens: 2048,
        inputTypes: ['text'],
        reasoningEnabled: false,
        effortSupportedLevels: ['low', 1, 'high'],
      })?.effortSupportedLevels,
    ).toEqual(['low', 'high']);
    expect(
      normalizeProviderModel({
        id: 'm1',
        displayName: 'M1',
        contextWindow: 1024,
        maxOutputTokens: 2048,
        inputTypes: ['text'],
        reasoningEnabled: false,
        effortSupportedLevels: null,
      })?.effortSupportedLevels,
    ).toBeNull();
    expect(
      normalizeProviderModel({
        id: 'm1',
        displayName: 'M1',
        contextWindow: 1024,
        maxOutputTokens: 2048,
        inputTypes: ['text'],
        reasoningEnabled: false,
        effortSupportedLevels: 'low',
      })?.effortSupportedLevels,
    ).toBeUndefined();
    expect(
      normalizeProviderModel({
        id: 'm1',
        displayName: 'M1',
        contextWindow: 1024,
        maxOutputTokens: 2048,
        inputTypes: ['text'],
        reasoningEnabled: true,
        reasoningLevels: [
          { tier: 'low', apiValue: 'low' },
          { tier: 'off', apiValue: 'off' },
        ],
      })?.reasoningLevels,
    ).toEqual([
      { tier: 'off', apiValue: 'off' },
      { tier: 'low', apiValue: 'low' },
    ]);
  });

  it('小数、非 1024 倍数或超出安全整数的 token 无法归一化', () => {
    const base = {
      id: 'm1',
      displayName: 'M1',
      contextWindow: 1024,
      maxOutputTokens: 2048,
      inputTypes: ['text'],
      reasoningEnabled: false,
    };
    expect(normalizeProviderModel({ ...base, maxOutputTokens: 8192.5 })).toBeNull();
    expect(normalizeProviderModel({ ...base, contextWindow: 1000 })).toBeNull();
    expect(normalizeProviderModel({ ...base, listedMaxOutputTokens: 1000 })).toBeNull();
    expect(
      normalizeProviderModel({ ...base, maxOutputTokens: Number.MAX_SAFE_INTEGER + 1 }),
    ).toBeNull();
  });
});
