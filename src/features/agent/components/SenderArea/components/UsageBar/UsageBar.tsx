import { BranchesOutlined } from '@ant-design/icons';
import { Button, Flex, Popover, Progress, Typography } from 'antd';
import {
  cacheHitRate,
  formatApproxTokens,
  formatTokenAmount,
  formatTokens,
  occupancyPercent,
  occupancyRatio,
  occupancyRows,
} from './utils';
import type { UsageBarProps } from './types';
import styles from './UsageBar.module.css';

/** 输入框下方的累计用量、缓存命中与上下文占用 */
export default function UsageBar({ usage, branch }: UsageBarProps) {
  const hasUsage = Boolean(usage && usage.inputTokens != null);
  if (!hasUsage && !branch) return null;
  const tokens = usage ? usage.totals.inputTokens + usage.totals.outputTokens : 0;
  const percent = usage ? occupancyPercent(usage) : undefined;
  const ratio = usage ? occupancyRatio(usage) : undefined;
  const hit = usage?.totals.cacheHitTokens;
  const miss = usage?.totals.cacheMissTokens;
  const usageRows = usage
    ? [
        { key: 'total', label: 'Token 用量', value: formatTokenAmount(tokens) },
        { key: 'hitRate', label: '缓存命中', value: cacheHitRate(usage) },
        {
          key: 'miss',
          label: '未缓存输入',
          value: miss == null ? '未知' : formatTokenAmount(miss),
        },
        {
          key: 'hit',
          label: '缓存读取',
          value: hit == null ? '未知' : formatTokenAmount(hit),
        },
        { key: 'output', label: '输出', value: formatTokenAmount(usage.totals.outputTokens) },
      ]
    : [];

  return (
    <Flex align="center" className={styles.bar}>
      {branch ? (
        <Button
          type="text"
          size="small"
          icon={<BranchesOutlined />}
          styles={{ root: { color: 'var(--app-color-text-tertiary)' } }}
          aria-label={`当前分支 ${branch}`}
        >
          {branch}
        </Button>
      ) : null}
      {hasUsage && usage ? (
        <Flex align="center" className={styles.usage}>
          <Popover
            trigger="click"
            content={
              <Flex vertical gap="var(--app-margin-xs)" className={styles.panel}>
                {usageRows.map((row) => (
                  <Flex
                    key={row.key}
                    align="center"
                    justify="space-between"
                    gap="var(--app-margin)"
                  >
                    <Typography.Text type="secondary">{row.label}</Typography.Text>
                    <Typography.Text>{row.value}</Typography.Text>
                  </Flex>
                ))}
              </Flex>
            }
          >
            <Button
              type="text"
              size="small"
              styles={{ root: { color: 'var(--app-color-text-tertiary)' } }}
            >
              {formatTokens(tokens)} · 缓存命中 {cacheHitRate(usage)}
            </Button>
          </Popover>
          {percent && usage.occupancy ? (
            <Popover
              trigger="click"
              content={
                <Flex vertical gap="var(--app-margin-xs)" className={styles.panel}>
                  <Flex align="center" justify="space-between" gap="var(--app-margin)">
                    <Typography.Text>上下文已用 {percent}</Typography.Text>
                    {usage.contextWindow && usage.inputTokens != null ? (
                      <Typography.Text type="secondary">
                        {formatApproxTokens(usage.inputTokens)} /{' '}
                        {formatTokens(usage.contextWindow)}
                      </Typography.Text>
                    ) : null}
                  </Flex>
                  {ratio != null ? (
                    <Progress percent={ratio} showInfo={false} size="small" />
                  ) : null}
                  {occupancyRows(usage.occupancy).map((row) => (
                    <Flex
                      key={row.key}
                      align="center"
                      justify="space-between"
                      gap="var(--app-margin)"
                    >
                      <Typography.Text type="secondary">{row.label}</Typography.Text>
                      <Typography.Text>{formatApproxTokens(row.value)}</Typography.Text>
                    </Flex>
                  ))}
                </Flex>
              }
            >
              <Button type="text" size="small">
                <Progress
                  type="circle"
                  className={styles.ring}
                  percent={ratio ?? 0}
                  size={14}
                  strokeWidth={18}
                  showInfo={false}
                  format={() => percent}
                  aria-label={`上下文已用 ${percent}`}
                />
              </Button>
            </Popover>
          ) : null}
        </Flex>
      ) : null}
    </Flex>
  );
}
