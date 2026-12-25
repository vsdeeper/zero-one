---
description: 页面表单用 antd Form；支持 placeholder 的控件必须写占位；多行输入默认可拖动高度；数字输入撑满一行且默认限制安全整数上限；字段说明用标签旁的问号且须用户语言；标签行上的操作放进 label 并靠右对齐；Switch 等开关项标签左控件右
alwaysApply: false
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# 表单组件

页面上要收集字段（标签、输入、校验、提交）时，用 antd `Form`、`Form.Item` 排版并绑定值。控件用 `Input`、`Input.TextArea`、`Select`、`InputNumber`、`Switch` 等。重复行用 `Form.List`。栅格只包在 `Form.Item` 外面，用 `Row` / `Col`。

```tsx
const [form] = Form.useForm<FormValues>();

<Form form={form} layout="vertical" onFinish={onSave}>
  <Form.Item
    label="标题"
    name="title"
    tooltip="用于列表和检索展示"
    rules={[{ required: true, whitespace: true, message: '请填写标题' }]}
  >
    <Input placeholder="请输入" />
  </Form.Item>
  <Button type="primary" htmlType="submit">
    保存
  </Button>
</Form>;
```

不要用 `div` / `Flex` 手写标签，再用受控 state 和自己画的错误提示拼一套：

```tsx
<Flex vertical gap="var(--app-margin-xs)">
  <span>标题</span>
  <Input value={title} onChange={(event) => setTitle(event.target.value)} />
  {titleError ? <span>{titleError}</span> : null}
  <Button onClick={handleSave}>保存</Button>
</Flex>
```

多个带标签的输入塞进一个自定义控件、内部再自己排版，同样不行；拆成 `Form.Item` 或 `Form.List`。`value` / `onChange` 只留给真正的单个自定义控件。

对话输入、工具栏上的单个搜索框不是表单，不必套 `Form`。

# 占位提示

凡支持 `placeholder` 的表单控件都必须写占位，禁止留空。没有更具体文案时用默认值：

- 文本类（`Input`、`Input.Password`、`Input.TextArea`、`InputNumber`、`Mentions` 等）→「请输入」
- 选择类（`Select`、`Cascader`、`TreeSelect`、`AutoComplete`、日期时间类等）→「请选择」

```tsx
<Input placeholder="请输入" />
<Input.Password placeholder="请输入" />
<InputNumber style={{ width: '100%' }} min={0} max={Number.MAX_SAFE_INTEGER} placeholder="请输入" />
<Select placeholder="请选择" options={options} />
```

不要漏写：

```tsx
<InputNumber style={{ width: '100%' }} min={1} max={Number.MAX_SAFE_INTEGER} />
<Select options={options} />
```

搜索框、带格式示例或需要点明选项范围的字段写自己的提示，例如「搜索模型」「请选择音色」「例如 deepseek-v4-flash」。`Switch`、`Checkbox`、`Radio`、`Slider` 等不支持占位的控件不必加。

# 多行输入

`Input.TextArea` 默认让用户拖右下角改变高度，用 `rows` 给定初始行数。antd 自带 `resize: vertical`。

```tsx
<Input.TextArea rows={2} placeholder="请输入" />
```

不要用 `autoSize`。它会写入 `resize: none` 和 `max-height`，拖动手柄失效：

```tsx
<Input.TextArea autoSize={{ minRows: 2, maxRows: 6 }} />
```

外层已经撑满高度时，仍保留 `resize: vertical`。

# 数字输入

表单里的 `InputNumber` 撑满所在列。antd 默认宽度是 90px，运行时写在组件 class 上，行内宽度才能压过它。

超过大约 16 位（超出 `Number.MAX_SAFE_INTEGER`）时，控件会把值收成另一个 `number`，保存下来的已不是用户输入。除非需求明确给了最大值，否则默认加 `max={Number.MAX_SAFE_INTEGER}`。已有更小业务上限时用该上限，不必再叠安全整数。

```tsx
<InputNumber style={{ width: '100%' }} min={0} max={Number.MAX_SAFE_INTEGER} placeholder="请输入" />
```

业务上限示例：

```tsx
<InputNumber style={{ width: '100%' }} min={0} max={100} placeholder="请输入" />
```

不要只在 CSS Module 里写 `width: 100%`，注入样式会盖掉它。一行里并排多个数字框时，撑满各自分到的那一列，不要缩回 90px。不要省略上限：

```tsx
<InputNumber style={{ width: '100%' }} min={1} placeholder="请输入" />
```

# 字段说明

输入框、多行文本的说明放在标签旁的问号里，用 `Form.Item` 的 `tooltip`。悬停问号才出现说明。

提示语用「用户语言」：写用户要做什么、会怎样，短句即可。不要写实现细节或内部名词（如 `settings.json`、Credential Manager、Keychain、IPC、DTO、凭据库 service 名等）。

```tsx
<Form.Item
  label="API 密钥"
  name="apiKey"
  tooltip="密钥由系统安全保存。已保存时可留空，不修改现有密钥。"
>
  <Input.Password placeholder="请输入" />
</Form.Item>
```

不要这样写：

```tsx
<Form.Item
  label="API 密钥"
  name="apiKey"
  tooltip="密钥保存在系统凭据库，不会写入 settings.json。已保存时留空表示不修改。"
>
  <Input.Password placeholder="请输入" />
</Form.Item>
```

不要把说明写成输入框下方的 `extra`：

```tsx
<Form.Item label="会话目录" extra="图片、文档和应用库都在这个目录下">
  <Input />
</Form.Item>
```

分组标题下的一句总说明可以留在标题旁边，那不是某个文本框的说明；文案同样用用户语言，不要堆平台/文件实现细节。

# 开关项布局

`Switch`（以及同类「标签 + 紧凑控件」）在竖排 `Form` 里默认也是上下结构；统一改成左右：标签与问号在左，控件在右，两端拉开。单字段用 `layout="horizontal"`，再用 CSS Module 把控件收成固宽并 `space-between`。

```tsx
<Form.Item
  className={styles.switchField}
  layout="horizontal"
  labelAlign="start"
  label="推理等级"
  name="reasoningEnabled"
  valuePropName="checked"
  tooltip="开关为功能级；档位 off 为任务级无思考"
  colon={false}
>
  <Switch />
</Form.Item>
```

```css
.switchField :global(.ant-form-item-row) {
  flex-wrap: nowrap;
  align-items: center;
  justify-content: space-between;
}

.switchField :global(.ant-form-item-control) {
  flex: none;
  width: auto;
  max-width: none;
}
```

不要保持竖排标签在上、开关在下：

```tsx
<Form.Item label="推理等级" name="reasoningEnabled" valuePropName="checked">
  <Switch />
</Form.Item>
```

也不要用外层 `Flex` 手写标签再放 `Switch`，仍走 `Form.Item`。

# 标签行上的操作

和字段标签同一行的操作（设置、刷新）写进 `Form.Item` 的 `label`，落在 `.ant-form-item-label` 里。文字在左，操作在右，和下面控件的右边缘对齐。

```tsx
<Form.Item
  className={styles.field}
  name="content"
  label={
    <Flex align="center" justify="space-between" className={styles.label}>
      朗读文字
      <span onMouseDown={(event) => event.preventDefault()}>
        <Button type="text" shape="circle" icon={<SettingOutlined />} />
      </span>
    </Flex>
  }
>
  <Input.TextArea rows={4} />
</Form>
```

```css
.field :global(.ant-form-item-label > label) {
  width: 100%;
}

/* 竖排时冒号只是 visibility:hidden，仍占在标签末尾。 */
.field :global(.ant-form-item-label > label::after) {
  display: none;
}

/* 对齐由 Flex 负责，这里只保留标签行作为 flex 项的伸缩约束。 */
.label {
  flex: 1;
  min-width: 0;
}
```

按钮包在 `<label>` 里，按下时要 `preventDefault`，避免焦点被转给输入框。

不要把操作绝对定位到表单项外面：

```tsx
<div className={styles.field}>
  <div className={styles.action}>
    <Button icon={<SettingOutlined />} />
  </div>
  <Form.Item label="朗读文字" name="content">
    <Input.TextArea rows={4} />
  </Form.Item>
</div>
```
