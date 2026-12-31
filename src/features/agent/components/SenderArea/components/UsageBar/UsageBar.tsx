import { Flex, Popover, Typography } from 'antd';
import { cacheHitRate, formatTokens, occupancyPercent, occupancyRows } from './utils';
import type { UsageBarProps } from './types';
import styles from './UsageBar.module.css';

/** 输入框下方的累计用量、缓存命中与上下文占用 */
export default function UsageBar({ usage }: UsageBarProps) {
  if (!usage || usage.inputTokens == null) return null;
  const tokens = usage.totals.inputTokens + usage.totals.outputTokens;
  const percent = occupancyPercent(usage);
  const hit = usage.totals.cacheHitTokens;
  const miss = usage.totals.cacheMissTokens;

  return (
    <Flex align="center" gap="var(--app-margin-sm)" className={styles.bar}>
      <Popover
        title="用量明细"
        content={
          <Flex vertical gap="var(--app-margin-xxs)">
            <Typography.Text>Token 用量 {formatTokens(tokens)}</Typography.Text>
            <Typography.Text>缓存命中 {cacheHitRate(usage)}</Typography.Text>
            <Typography.Text>
              未缓存输入 {miss == null ? '未知' : formatTokens(miss)}
            </Typography.Text>
            <Typography.Text>缓存读取 {hit == null ? '未知' : formatTokens(hit)}</Typography.Text>
            <Typography.Text>输出 {formatTokens(usage.totals.outputTokens)}</Typography.Text>
          </Flex>
        }
      >
        <Typography.Text type="secondary">
          {formatTokens(tokens)} · 缓存 {cacheHitRate(usage)}
        </Typography.Text>
      </Popover>
      {percent && usage.occupancy ? (
        <Popover
          title="占用明细"
          content={
            <Flex vertical gap="var(--app-margin-xxs)">
              <Typography.Text>
                {percent}
                {usage.contextWindow
                  ? ` · ~${formatTokens(usage.inputTokens)} / ${formatTokens(usage.contextWindow)}`
                  : ''}
              </Typography.Text>
              {occupancyRows(usage.occupancy).map((row) => (
                <Typography.Text key={row.key}>
                  {row.label} {formatTokens(row.value)}
                </Typography.Text>
              ))}
            </Flex>
          }
        >
          <Typography.Text type="secondary">{percent}</Typography.Text>
        </Popover>
      ) : null}
    </Flex>
  );
}
