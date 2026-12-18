import { useState } from 'react';
import { App, Button, Input, Popconfirm, Space, Table, Typography } from 'antd';
import { DATE_TIME_MINUTE_FORMAT } from '@/constants/datetime';
import { toErrorMessage } from '@/lib/api';
import { formatDateTime } from '@/utils/datetime';
import { useCreateItem, useDeleteItem, useItems } from './hooks/use-items';
import styles from './ItemsPage.module.css';

/**
 * 示例页面：一条纵向链路的最小跑通样板
 * 命令层 → 服务层 → 仓储层 → DTO → 前端 api → hook → 页面
 */
export default function ItemsPage() {
  const { message } = App.useApp();
  const [name, setName] = useState('');
  const [note, setNote] = useState('');
  const { data, isLoading, isError } = useItems();
  const create = useCreateItem();
  const remove = useDeleteItem();

  const handleAdd = () => {
    const trimmed = name.trim();
    if (!trimmed) return;
    create.mutate(
      { name: trimmed, note: note.trim() },
      {
        onSuccess: () => {
          setName('');
          setNote('');
        },
        onError: (error) => message.error(toErrorMessage(error)),
      },
    );
  };

  const handleDelete = (id: string) => {
    remove.mutate(id, {
      onSuccess: () => message.success('已删除'),
      onError: (error) => message.error(toErrorMessage(error)),
    });
  };

  return (
    <div className={styles.page}>
      <Typography.Paragraph type="secondary" className={styles.intro}>
        这条链路是骨架的样板：commands → services → db → dto → 前端 api → hook → 页面。
        换成自己的业务时，照同样的分层新增一组文件即可。
      </Typography.Paragraph>

      <Space.Compact style={{ width: '100%', marginBottom: 12 }}>
        <Input placeholder="名称" value={name} onChange={(e) => setName(e.target.value)} />
        <Input placeholder="备注（可选）" value={note} onChange={(e) => setNote(e.target.value)} />
        <Button type="primary" loading={create.isPending} onClick={handleAdd}>
          新增
        </Button>
      </Space.Compact>

      <Table
        rowKey="id"
        loading={isLoading}
        dataSource={data}
        pagination={false}
        locale={{ emptyText: isError ? '加载失败，请检查数据库状态' : '暂无数据' }}
        columns={[
          { title: '名称', dataIndex: 'name' },
          { title: '备注', dataIndex: 'note', render: (value: string) => value || '-' },
          {
            title: '创建时间',
            dataIndex: 'createdAt',
            width: 200,
            render: (value: string) => formatDateTime(value, DATE_TIME_MINUTE_FORMAT),
          },
          {
            title: '操作',
            dataIndex: 'id',
            width: 100,
            render: (id: string) => (
              <Popconfirm
                title="删除这条记录？"
                okText="确认删除"
                cancelText="取消"
                onConfirm={() => handleDelete(id)}
              >
                <Button type="link" size="small" danger loading={remove.isPending}>
                  删除
                </Button>
              </Popconfirm>
            ),
          },
        ]}
      />
    </div>
  );
}
