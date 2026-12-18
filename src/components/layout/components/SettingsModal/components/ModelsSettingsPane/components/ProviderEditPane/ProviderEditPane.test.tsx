import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';
import { getProvidersSettings, mapEffortLevelsToReasoning } from '@/components/model-providers';
import type { ProviderModel } from '@/types/provider';

const api = vi.hoisted(() => ({
  hasProviderSecret: vi.fn(),
  setProviderSecret: vi.fn(),
  deleteProviderSecret: vi.fn(),
  listProviderModels: vi.fn(),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return { ...actual, ...api };
});

import { setProvidersSettings } from '@/components/model-providers/store';
import ProviderEditPane from './ProviderEditPane';

const savedModel: ProviderModel = {
  id: 'deepseek-chat',
  displayName: 'Chat',
  contextWindow: 65536,
  maxOutputTokens: 8192,
  inputTypes: ['text'],
  reasoningEnabled: false,
  reasoningLevels: [],
};

function renderPane(editingId: string | null) {
  const onClose = vi.fn();
  renderWithProviders(<ProviderEditPane editingId={editingId} onClose={onClose} />);
  return { onClose };
}

const saveButton = () => screen.getByRole('button', { name: /保\s*存/ });

describe('ProviderEditPane', () => {
  beforeEach(async () => {
    Object.values(api).forEach((mock) => mock.mockReset());
    api.hasProviderSecret.mockResolvedValue(false);
    api.setProviderSecret.mockResolvedValue(undefined);
    api.deleteProviderSecret.mockResolvedValue(undefined);
    await setProvidersSettings({ items: [] });
  });

  it('添加模式默认选中首个可用供应商，保存时写密钥与元数据', async () => {
    const user = userEvent.setup();
    const { onClose } = renderPane(null);

    expect(await screen.findByText('DeepSeek API')).toBeInTheDocument();
    await user.type(screen.getByPlaceholderText('请输入'), '  sk-new  ');
    await user.click(saveButton());

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(api.setProviderSecret).toHaveBeenCalledWith('deepseek', 'sk-new');
    expect(getProvidersSettings().items).toEqual([{ id: 'deepseek', models: [] }]);
    expect(await screen.findByText('已保存')).toBeInTheDocument();
  });

  it('未填密钥且未保存过时拒绝获取模型', async () => {
    const user = userEvent.setup();
    renderPane(null);

    await user.click(await screen.findByRole('button', { name: '获取可用模型' }));

    expect(await screen.findByText('请先填写 API 密钥')).toBeInTheDocument();
    expect(api.listProviderModels).not.toHaveBeenCalled();
  });

  it('用临时密钥获取模型，勾选后写入列表并随保存落盘', async () => {
    const user = userEvent.setup();
    api.listProviderModels.mockResolvedValue([
      { id: 'deepseek-chat', name: 'Chat', contextWindow: 65536, inputModalities: ['text'] },
      { id: 'deepseek-reasoner', name: null, effortSupportedLevels: ['high'] },
    ]);
    const { onClose } = renderPane(null);

    await user.type(await screen.findByPlaceholderText('请输入'), 'sk-temp');
    await user.click(screen.getByRole('button', { name: '获取可用模型' }));

    expect(api.listProviderModels).toHaveBeenCalledWith({
      providerId: 'deepseek',
      baseUrl: 'https://api.deepseek.com',
      apiKey: 'sk-temp',
    });
    expect(await screen.findByRole('checkbox', { name: 'deepseek-chat' })).toBeChecked();
    await user.click(screen.getByRole('button', { name: '更新列表' }));
    expect(await screen.findByRole('button', { name: 'Chat' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'deepseek-reasoner' })).toBeInTheDocument();

    await user.click(saveButton());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    const [entry] = getProvidersSettings().items;
    expect(entry.models.map((model) => model.id)).toEqual(['deepseek-chat', 'deepseek-reasoner']);
    expect(entry.models[0]).toMatchObject({ contextWindow: 65536, maxOutputTokens: 8192 });
    expect(entry.models[1]).toMatchObject({
      displayName: 'deepseek-reasoner',
      inputTypes: ['text'],
      reasoningEnabled: false,
    });
    const expectedLevels = mapEffortLevelsToReasoning(['high'], 'deepseek');
    expect(expectedLevels.length).toBeGreaterThan(0);
    expect(entry.models[1].reasoningLevels).toEqual(expectedLevels);
  });

  it('获取模型失败时提示后端错误', async () => {
    const user = userEvent.setup();
    api.listProviderModels.mockRejectedValue({ code: 'config', message: '列模型失败 (401)' });
    renderPane(null);

    await user.type(await screen.findByPlaceholderText('请输入'), 'sk-bad');
    await user.click(screen.getByRole('button', { name: '获取可用模型' }));

    expect(await screen.findByText('列模型失败 (401)')).toBeInTheDocument();
    expect(screen.queryByText('选择模型')).not.toBeInTheDocument();
  });

  it('编辑模式已有密钥时留空保存不覆盖密钥', async () => {
    const user = userEvent.setup();
    api.hasProviderSecret.mockResolvedValue(true);
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [savedModel] }] });
    const { onClose } = renderPane('deepseek');

    expect(await screen.findByPlaceholderText('已保存，留空则不修改')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Chat' })).toBeInTheDocument();
    await user.click(saveButton());

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(api.setProviderSecret).not.toHaveBeenCalled();
    expect(getProvidersSettings().items).toEqual([{ id: 'deepseek', models: [savedModel] }]);
  });

  it('切换离开后迟到的密钥查询结果不生效', async () => {
    let resolveSecret: (has: boolean) => void = () => {};
    api.hasProviderSecret.mockReturnValue(
      new Promise<boolean>((resolve) => {
        resolveSecret = resolve;
      }),
    );
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [savedModel] }] });
    const { rerender } = renderWithProviders(
      <ProviderEditPane editingId="deepseek" onClose={vi.fn()} />,
    );
    await screen.findByRole('button', { name: 'Chat' });

    rerender(<ProviderEditPane editingId={null} onClose={vi.fn()} />);
    await act(async () => resolveSecret(true));

    expect(screen.getByPlaceholderText('请输入')).toBeInTheDocument();
    expect(screen.queryByPlaceholderText('已保存，留空则不修改')).not.toBeInTheDocument();
  });

  it('编辑模式推理关闭时保存仍保留已存档位', async () => {
    const user = userEvent.setup();
    const modelWithLevels: ProviderModel = {
      ...savedModel,
      reasoningLevels: [{ tier: 'high', apiValue: 'high' }],
    };
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [modelWithLevels] }] });
    const { onClose } = renderPane('deepseek');

    await screen.findByRole('button', { name: 'Chat' });
    await user.click(saveButton());

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(getProvidersSettings().items).toEqual([{ id: 'deepseek', models: [modelWithLevels] }]);
  });

  it('编辑模式删除供应商时同时删除密钥', async () => {
    const user = userEvent.setup();
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [] }] });
    const { onClose } = renderPane('deepseek');

    await user.click(await screen.findByRole('button', { name: /删\s*除/ }));
    const buttons = await screen.findAllByRole('button', { name: /删\s*除/ });
    await user.click(buttons[buttons.length - 1]);

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(api.deleteProviderSecret).toHaveBeenCalledWith('deepseek');
    expect(getProvidersSettings().items).toEqual([]);
  });

  it('模型字段校验失败时不保存并展开出错行', async () => {
    const user = userEvent.setup();
    await setProvidersSettings({
      items: [{ id: 'deepseek', models: [{ ...savedModel, id: '', displayName: '' }] }],
    });
    const { onClose } = renderPane('deepseek');

    await screen.findByRole('button', { name: '未命名模型' });
    expect(screen.queryByRole('textbox', { name: '模型 ID' })).not.toBeInTheDocument();
    await user.click(saveButton());

    expect(await screen.findByText('请填写模型 ID')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: '模型 ID' })).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });
});
