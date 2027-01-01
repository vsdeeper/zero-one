/** 去掉节点及其后代上的原生 title，避免浏览器自带悬停提示 */
export function stripNativeTitles(root: ParentNode) {
  if (root instanceof Element && root.hasAttribute('title')) {
    root.removeAttribute('title');
  }
  for (const el of root.querySelectorAll('[title]')) {
    el.removeAttribute('title');
  }
}
