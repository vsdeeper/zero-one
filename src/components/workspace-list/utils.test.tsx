import { describe, expect, it } from 'vitest';
import { stripNativeTitles } from './utils';

describe('stripNativeTitles', () => {
  it('去掉自身和后代上的原生 title', () => {
    const root = document.createElement('div');
    root.setAttribute('title', '列表');
    const item = document.createElement('li');
    item.setAttribute('title', '聊天');
    root.append(item);

    stripNativeTitles(root);

    expect(root.hasAttribute('title')).toBe(false);
    expect(item.hasAttribute('title')).toBe(false);
  });
});
