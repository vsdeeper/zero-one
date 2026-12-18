import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import SelectModelsModal from './SelectModelsModal';

const models = [
  { id: 'deepseek-chat', name: 'Chat' },
  { id: 'deepseek-reasoner', name: 'Reasoner' },
  { id: 'deepseek-coder', name: null },
];

function renderModal(initialSelectedIds: string[]) {
  const onConfirm = vi.fn();
  const element = (open: boolean) => (
    <SelectModelsModal
      open={open}
      models={models}
      initialSelectedIds={initialSelectedIds}
      onCancel={vi.fn()}
      onConfirm={onConfirm}
    />
  );
  const view = render(element(false));
  // 打开时按当前已选重算勾选，需经历 closed → open
  view.rerender(element(true));
  return { onConfirm, setOpen: (open: boolean) => view.rerender(element(open)) };
}

describe('SelectModelsModal', () => {
  it('已选与可用无交集时默认全选', async () => {
    const user = userEvent.setup();
    const { onConfirm } = renderModal(['other-model']);

    await screen.findByText('选择模型');
    await user.click(screen.getByRole('button', { name: '更新列表' }));

    expect(onConfirm).toHaveBeenCalledWith([
      'deepseek-chat',
      'deepseek-reasoner',
      'deepseek-coder',
    ]);
  });

  it('保留与可用列表有交集的已选项', async () => {
    const user = userEvent.setup();
    const { onConfirm } = renderModal(['deepseek-reasoner', 'removed-model']);

    expect(await screen.findByRole('checkbox', { name: 'deepseek-reasoner' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'deepseek-chat' })).not.toBeChecked();
    await user.click(screen.getByRole('button', { name: '更新列表' }));

    expect(onConfirm).toHaveBeenCalledWith(['deepseek-reasoner']);
  });

  it('重新打开时立即丢弃上次未确认的勾选与搜索词', async () => {
    const user = userEvent.setup();
    const { setOpen } = renderModal(['deepseek-chat']);

    await user.click(await screen.findByRole('checkbox', { name: 'deepseek-reasoner' }));
    await user.type(screen.getByPlaceholderText('搜索模型'), 'reason');
    setOpen(false);
    setOpen(true);

    expect(screen.getByPlaceholderText('搜索模型')).toHaveValue('');
    expect(screen.getByRole('checkbox', { name: 'deepseek-chat' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'deepseek-reasoner' })).not.toBeChecked();
  });

  it('按 id 或名称搜索，全选只作用于筛选结果', async () => {
    const user = userEvent.setup();
    const { onConfirm } = renderModal(['deepseek-chat']);

    await user.type(await screen.findByPlaceholderText('搜索模型'), 'reason');
    expect(screen.queryByRole('checkbox', { name: 'deepseek-chat' })).not.toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'deepseek-reasoner' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '全选' }));
    expect(screen.getByRole('button', { name: '取消全选' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更新列表' }));
    expect(onConfirm).toHaveBeenLastCalledWith(['deepseek-chat', 'deepseek-reasoner']);

    await user.click(screen.getByRole('button', { name: '取消全选' }));
    await user.click(screen.getByRole('button', { name: '更新列表' }));
    expect(onConfirm).toHaveBeenLastCalledWith(['deepseek-chat']);
  });
});
