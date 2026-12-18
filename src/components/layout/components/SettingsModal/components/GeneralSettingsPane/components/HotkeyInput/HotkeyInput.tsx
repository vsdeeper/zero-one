import { Input } from 'antd';
import { eventToAccelerator, formatAcceleratorForDisplay } from '@/components/color-picker/hotkey';

type HotkeyInputProps = {
  value: string;
  disabled?: boolean;
  onChange: (accelerator: string) => void;
};

/** 聚焦后按下组合键录制全局快捷键 */
export default function HotkeyInput({ value, disabled, onChange }: HotkeyInputProps) {
  return (
    <Input
      value={formatAcceleratorForDisplay(value)}
      disabled={disabled}
      placeholder="按下组合键"
      readOnly
      style={{ width: 200 }}
      onKeyDown={(event) => {
        event.preventDefault();
        event.stopPropagation();
        const accelerator = eventToAccelerator(event.nativeEvent);
        if (accelerator) {
          onChange(accelerator);
        }
      }}
    />
  );
}
