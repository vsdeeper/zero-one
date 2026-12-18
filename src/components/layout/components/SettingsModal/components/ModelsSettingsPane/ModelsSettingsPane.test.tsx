import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';
import { getProvidersSettings } from '@/components/model-providers';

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
import ModelsSettingsPane from './ModelsSettingsPane';

function renderPane() {
  renderWithProviders(<ModelsSettingsPane />);
}

describe('ModelsSettingsPane', () => {
  beforeEach(async () => {
    Object.values(api).forEach((mock) => mock.mockReset());
    api.hasProviderSecret.mockResolvedValue(true);
    api.deleteProviderSecret.mockResolvedValue(undefined);
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [] }] });
  });

  it('列出已添加供应商与密钥配置状态', async () => {
    renderPane();

    expect(screen.getByText('DeepSeek API')).toBeInTheDocument();
    expect(await screen.findByText('已配置 API 密钥')).toBeInTheDocument();
    expect(api.hasProviderSecret).toHaveBeenCalledWith('deepseek');
  });

  it('读取密钥状态失败时提示并按未配置展示', async () => {
    api.hasProviderSecret.mockRejectedValue({ code: 'secret', message: '无法访问系统凭据库' });
    renderPane();

    expect(await screen.findByText('无法访问系统凭据库')).toBeInTheDocument();
    expect(screen.getByText('未配置 API 密钥')).toBeInTheDocument();
  });

  it('目录中的供应商都已添加时不再进入添加态', async () => {
    const user = userEvent.setup();
    renderPane();

    await user.click(screen.getByRole('button', { name: /添加模型供应商/ }));

    expect(await screen.findByText('已添加全部可用供应商')).toBeInTheDocument();
    expect(screen.queryByText('提供商')).not.toBeInTheDocument();
  });

  it('编辑后返回列表', async () => {
    const user = userEvent.setup();
    renderPane();

    await user.click(screen.getByRole('button', { name: /编\s*辑/ }));
    expect(await screen.findByText('提供商')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /取\s*消/ }));
    expect(await screen.findByRole('button', { name: /添加模型供应商/ })).toBeInTheDocument();
  });

  it('确认删除后移除元数据与密钥', async () => {
    const user = userEvent.setup();
    renderPane();

    await user.click(screen.getByRole('button', { name: /删\s*除/ }));
    const buttons = await screen.findAllByRole('button', { name: /删\s*除/ });
    await user.click(buttons[buttons.length - 1]);

    await waitFor(() => expect(api.deleteProviderSecret).toHaveBeenCalledWith('deepseek'));
    expect(getProvidersSettings().items).toEqual([]);
    expect(await screen.findByText('已删除')).toBeInTheDocument();
  });
});
