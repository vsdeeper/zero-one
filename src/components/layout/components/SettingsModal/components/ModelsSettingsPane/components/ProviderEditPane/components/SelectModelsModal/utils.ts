/** 已选与可用列表有交集则保留；否则默认全选 */
export function resolveInitialSelected(initialIds: string[], availableIds: string[]): string[] {
  const matched = initialIds.filter((id) => availableIds.includes(id));
  return matched.length > 0 ? matched : [...availableIds];
}
