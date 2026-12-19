import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Form } from 'antd';
import type { FormInstance } from 'antd';
import { createRef } from 'react';
import { describe, expect, it } from 'vitest';
import type { ProviderModel } from '@/types/provider';
import ModelListEditor from './ModelListEditor';
import type { ModelListExpandSignal } from './ModelListEditor';

type Values = { models: ProviderModel[] };

const chatModel: ProviderModel = {
  id: 'deepseek-chat',
  displayName: 'Chat',
  contextWindow: 65536,
  maxOutputTokens: 8192,
  inputTypes: ['text'],
  reasoningEnabled: false,
  reasoningLevels: [],
};

function renderEditor(models: ProviderModel[] = [chatModel]) {
  const formRef = createRef<FormInstance<Values>>();
  const element = (expandSignal: ModelListExpandSignal | null) => (
    <Form ref={formRef} initialValues={{ models }}>
      <ModelListEditor providerId="deepseek" expandSignal={expandSignal} />
    </Form>
  );
  const view = render(element(null));
  const values = () => formRef.current!.getFieldsValue(true) as Values;
  const rerender = (expandSignal: ModelListExpandSignal) => view.rerender(element(expandSignal));
  return { values, rerender };
}

describe('ModelListEditor', () => {
  it('行默认折叠，点击标题展开后可编辑字段', async () => {
    const user = userEvent.setup();
    renderEditor();

    expect(screen.queryByRole('textbox', { name: '模型 ID' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Chat' }));

    expect(screen.getByRole('textbox', { name: '模型 ID' })).toHaveValue('deepseek-chat');
    expect(screen.getByRole('textbox', { name: '显示名称' })).toHaveValue('Chat');
  });

  it('添加模型追加空行并自动展开', async () => {
    const user = userEvent.setup();
    const { values } = renderEditor([]);

    await user.click(screen.getByRole('button', { name: /添加模型/ }));

    expect(await screen.findByRole('button', { name: '未命名模型' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('textbox', { name: '模型 ID' })).toHaveValue(''));
    expect(values().models).toHaveLength(1);
    expect(values().models[0]).toMatchObject({ id: '', inputTypes: ['text'], reasoningLevels: [] });
  });

  it('开启推理时按供应商预填默认档位，可追加与删除档位', async () => {
    const user = userEvent.setup();
    const { values } = renderEditor();

    await user.click(screen.getByRole('button', { name: 'Chat' }));
    await user.click(screen.getByRole('switch', { name: /推理等级/ }));

    await screen.findByText('API 参数值');
    expect(values().models[0].reasoningLevels).toEqual([
      { tier: 'low', apiValue: 'low' },
      { tier: 'medium', apiValue: 'high' },
      { tier: 'high', apiValue: 'high' },
    ]);

    await user.click(screen.getByRole('button', { name: /添加档位/ }));
    expect(values().models[0].reasoningLevels).toContainEqual({ tier: 'off', apiValue: 'off' });

    // 第一个删除按钮属于模型行，其后依次是各档位
    await user.click(screen.getAllByRole('button', { name: 'delete' })[1]);
    const confirm = await screen.findByRole('tooltip');
    await user.click(within(confirm).getByRole('button', { name: /删\s*除/ }));
    await waitFor(() => expect(values().models[0].reasoningLevels).toHaveLength(3));
    expect(values().models[0].reasoningLevels.map((item) => item.tier)).not.toContain('low');
  });

  it('推理打开时不能删掉最后一档', async () => {
    const user = userEvent.setup();
    const { values } = renderEditor([
      {
        ...chatModel,
        reasoningEnabled: true,
        reasoningLevels: [{ tier: 'high', apiValue: 'high' }],
      },
    ]);

    await user.click(screen.getByRole('button', { name: 'Chat' }));
    await screen.findByText('API 参数值');

    const deleteButtons = screen.getAllByRole('button', { name: 'delete' });
    expect(deleteButtons[1]).toBeDisabled();
    expect(values().models[0].reasoningLevels).toEqual([{ tier: 'high', apiValue: 'high' }]);
  });

  it('开启推理时若有接口支持集则按实际档位预填', async () => {
    const user = userEvent.setup();
    const { values } = renderEditor([
      {
        ...chatModel,
        effortSupportedLevels: ['low', 'high', 'max'],
        reasoningLevels: [],
      },
    ]);

    await user.click(screen.getByRole('button', { name: 'Chat' }));
    await user.click(screen.getByRole('switch', { name: /推理等级/ }));

    await screen.findByText('API 参数值');
    expect(values().models[0].reasoningLevels).toEqual([
      { tier: 'off', apiValue: 'off' },
      { tier: 'low', apiValue: 'low' },
      { tier: 'high', apiValue: 'high' },
      { tier: 'max', apiValue: 'max' },
    ]);
  });

  it('有接口支持集时档位选项与添加只含实际档位', async () => {
    const user = userEvent.setup();
    renderEditor([
      {
        ...chatModel,
        reasoningEnabled: true,
        effortSupportedLevels: ['low', 'high', 'max'],
        reasoningLevels: [
          { tier: 'off', apiValue: 'off' },
          { tier: 'low', apiValue: 'low' },
          { tier: 'high', apiValue: 'high' },
          { tier: 'max', apiValue: 'max' },
        ],
      },
    ]);

    await user.click(screen.getByRole('button', { name: 'Chat' }));
    await screen.findByText('API 参数值');

    await user.click(screen.getAllByRole('combobox')[0]);
    const visibleTitles = await waitFor(() => {
      const titles = [
        ...document.querySelectorAll(
          '.ant-select-dropdown:not(.ant-select-dropdown-hidden) .ant-select-item-option',
        ),
      ].map((item) => item.getAttribute('title'));
      expect(titles.length).toBeGreaterThan(0);
      return titles;
    });
    expect(visibleTitles).toEqual(['off', 'low', 'high', 'max']);
    expect(screen.getByRole('button', { name: /添加档位/ })).toBeDisabled();
  });

  it('旧档位不在接口支持集内时当前行仍显示该值', async () => {
    const user = userEvent.setup();
    renderEditor([
      {
        ...chatModel,
        reasoningEnabled: true,
        effortSupportedLevels: ['low', 'high', 'max'],
        reasoningLevels: [{ tier: 'minimal', apiValue: 'low' }],
      },
    ]);

    await user.click(screen.getByRole('button', { name: 'Chat' }));
    await user.click(screen.getAllByRole('combobox')[0]);
    const visibleTitles = await waitFor(() => {
      const titles = [
        ...document.querySelectorAll(
          '.ant-select-dropdown:not(.ant-select-dropdown-hidden) .ant-select-item-option',
        ),
      ].map((item) => item.getAttribute('title'));
      expect(titles.length).toBeGreaterThan(0);
      return titles;
    });
    expect(visibleTitles).toEqual(['off', 'minimal', 'low', 'high', 'max']);
  });

  it('删除模型需二次确认', async () => {
    const user = userEvent.setup();
    const { values } = renderEditor();

    await user.click(screen.getByRole('button', { name: 'delete' }));
    expect(values().models).toHaveLength(1);
    await user.click(await screen.findByRole('button', { name: /删\s*除/ }));

    await waitFor(() => expect(values().models).toHaveLength(0));
    expect(screen.queryByRole('button', { name: 'Chat' })).not.toBeInTheDocument();
  });

  it('再次点击标题折叠已展开的行', async () => {
    const user = userEvent.setup();
    renderEditor();

    await user.click(screen.getByRole('button', { name: 'Chat' }));
    expect(screen.getByRole('textbox', { name: '模型 ID' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Chat' }));

    expect(screen.queryByRole('textbox', { name: '模型 ID' })).not.toBeInTheDocument();
  });

  it('展开信号为空或下标不存在时保持折叠', () => {
    const { rerender } = renderEditor();

    rerender({ nonce: 1, fieldIndexes: [] });
    rerender({ nonce: 2, fieldIndexes: [5] });

    expect(screen.queryByRole('textbox', { name: '模型 ID' })).not.toBeInTheDocument();
  });

  it('校验失败信号展开对应行', async () => {
    const { rerender } = renderEditor([chatModel, { ...chatModel, id: 'b', displayName: 'B' }]);

    expect(screen.queryByRole('textbox', { name: '模型 ID' })).not.toBeInTheDocument();
    rerender({ nonce: 1, fieldIndexes: [1] });

    expect(await screen.findByRole('textbox', { name: '模型 ID' })).toHaveValue('b');
  });
});
