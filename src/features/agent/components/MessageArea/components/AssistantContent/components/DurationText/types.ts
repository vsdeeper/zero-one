/** 耗时数值与单位；展示格式由 DurationText 统一拼接 */
export type DurationValue = {
  duration: number | string;
  unit: '秒' | '毫秒';
};

export type DurationTextProps = DurationValue;
