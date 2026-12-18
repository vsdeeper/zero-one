import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';

const { listItems, createItem, deleteItem } = vi.hoisted(() => ({
  listItems: vi.fn(async () => [
    { id: '1', name: '示例条目', note: '备注', createdAt: '2026-01-01T00:00:00Z' },
  ]),
  createItem: vi.fn(async (input: { name: string; note: string }) => ({
    id: '2',
    ...input,
    createdAt: '2026-01-01T00:00:00Z',
  })),
  deleteItem: vi.fn(async () => 1),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return { ...actual, listItems, createItem, deleteItem };
});

import ItemsPage from './ItemsPage';

function renderPage() {
  return renderWithProviders(<ItemsPage />);
}

describe('ItemsPage', () => {
  it('渲染后端返回的条目列表', async () => {
    renderPage();
    // 等表格单元格（表头也叫「备注」，不能用它判断数据已到）
    expect(await screen.findByRole('cell', { name: '备注' })).toBeInTheDocument();
    expect(screen.getByRole('cell', { name: '示例条目' })).toBeInTheDocument();
  });

  it('删除需二次确认，确认后调用 deleteItem', async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByRole('cell', { name: '备注' });

    await user.click(screen.getByRole('button', { name: '删除' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));

    expect(deleteItem).toHaveBeenCalledWith('1');
  });

  it('新增前 trim 名称与备注', async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByRole('cell', { name: '备注' });

    await user.type(screen.getByPlaceholderText('名称'), '  新条目  ');
    await user.type(screen.getByPlaceholderText('备注（可选）'), '  说明  ');
    await user.click(screen.getByRole('button', { name: /新\s*增/ }));

    expect(createItem).toHaveBeenCalledWith({ name: '新条目', note: '说明' });
  });
});
