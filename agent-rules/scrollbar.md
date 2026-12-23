---
description: 自定义滚动条集中写在全局样式；Chromium 须先清掉 scrollbar-width/color，否则会退回系统滚动条
alwaysApply: false
paths:
  - 'src/**/*.css'
  - 'src/**/*.{ts,tsx}'
---

# 自定义滚动条

自定义滚动条样式集中写在全局样式里，组件不要各自再写一套。尺寸和颜色优先复用项目已有的滚动条变量；还没有时在全局样式中定义，不要在组件里写死数值。只有滚动发生在 Shadow DOM、文档样式进不去时，才在该组件注入的样式里重复同一套写法。

嵌套滚动容器的底色和页面不同、全局滑块色会看不清时，只在该滚动容器上覆盖已有的滚动条颜色（以及必要时的尺寸）变量，不要另写一套伪元素规则。第三方组件自绘的滚动条不受全局伪元素影响，按该组件实际节点覆盖；全应用要统一的覆盖写在全局样式里，不要散落在单个业务组件中。

Chromium 在只改滚动条 CSS 变量时，不一定重绘 `::-webkit-scrollbar-thumb`。需要动态显隐滑块时，在保留全局尺寸、轨道和箭头规则的前提下，用状态类直接改该容器的 thumb 背景。

## Chromium 会忽略伪元素

`scrollbar-width` 或 `scrollbar-color` 的计算值只要不是 `auto`，Chromium 就会忽略 `::-webkit-scrollbar`。`scrollbar-color` 会继承，祖先上的非 `auto` 值也会让后代退回系统滚动条。

因此标准属性和 webkit 伪元素必须拆开：Firefox 等没有伪元素的浏览器才写 `scrollbar-width` / `scrollbar-color`；Chromium 分支先把这两项清掉，再写伪元素。Windows 在自定义滚动条后会改用经典样式，还要去掉两端箭头。

下面变量名以项目全局样式里已有的为准；示例沿用常见命名。

```css
/* ❌ Chromium 里和伪元素写在一起，或漏掉 unset，滚动条会保持系统外观 */
* {
  scrollbar-width: thin;
  scrollbar-color: var(--scrollbar-color) transparent;
}
*::-webkit-scrollbar {
  width: var(--scrollbar-size);
}

/* ✅ */
@supports not selector(::-webkit-scrollbar) {
  * {
    scrollbar-width: thin;
    scrollbar-color: var(--scrollbar-color) transparent;
  }
}

@supports selector(::-webkit-scrollbar) {
  * {
    scrollbar-width: unset !important;
    scrollbar-color: unset !important;
  }

  *::-webkit-scrollbar {
    width: var(--scrollbar-size) !important;
    height: var(--scrollbar-size) !important;
  }

  *::-webkit-scrollbar-track,
  *::-webkit-scrollbar-corner {
    background: transparent !important;
  }

  *::-webkit-scrollbar-thumb {
    background: var(--scrollbar-color) !important;
    border-radius: 999px !important;
  }

  *::-webkit-scrollbar-thumb:hover {
    background: var(--scrollbar-hover-color) !important;
  }

  *::-webkit-scrollbar-button {
    display: none !important;
    width: 0 !important;
    height: 0 !important;
  }
}
```

## Shadow DOM

页面选择器和 CSS Modules 进不了 Shadow DOM，构造样式表里的滚动条伪元素也不可靠。优先把滚动放到 Light DOM 容器，让全局样式生效。必须在 Shadow DOM 内滚动时，把上面同一套规则写进该组件注入的样式，选择器改成内部滚动节点，不要只改外层。
