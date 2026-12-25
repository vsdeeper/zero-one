---
description: 写或改滚动条样式、滚动容器外观，或 Shadow DOM 内滚动时读取
paths:
  - 'src/**/*.css'
  - 'src/**/*.{ts,tsx}'
---

# 自定义滚动条

自定义滚动条样式集中写在全局样式里，组件不要各自再写一套。尺寸和颜色复用已有滚动条变量；还没有时在全局样式中定义。

嵌套滚动容器的底色和页面不同、全局滑块色会看不清时，只在该滚动容器上覆盖已有的滚动条颜色（以及必要时的尺寸）变量。第三方组件自绘的滚动条按该组件实际节点覆盖；全应用要统一的覆盖写在全局样式里。

Chromium 在只改滚动条 CSS 变量时，不一定重绘 `::-webkit-scrollbar-thumb`。需要动态显隐滑块时，在保留全局尺寸、轨道和箭头规则的前提下，用状态类直接改该容器的 thumb 背景。

## Chromium 会忽略伪元素

`scrollbar-width` 或 `scrollbar-color` 只要不是 `auto`，Chromium 就会忽略 `::-webkit-scrollbar`；`scrollbar-color` 还会继承。标准属性和伪元素必须拆开：没有伪元素的浏览器才写标准属性；Chromium 先把这两项清掉，再写伪元素。Windows 自定义滚动条后还要去掉两端箭头。

```css
/* ❌ 和伪元素写在一起，或漏掉 unset，Chromium 会退回系统滚动条 */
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

  *::-webkit-scrollbar-button {
    display: none !important;
  }
}
```

## Shadow DOM

优先把滚动放到 Light DOM，让全局样式生效。必须在 Shadow DOM 内滚动时，把同一套规则写进该组件注入的样式，选择器对准内部滚动节点。
