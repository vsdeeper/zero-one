import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import AppHeader from './AppHeader';

describe('AppHeader', () => {
  it('展示传入的页头标题', () => {
    render(<AppHeader title="工作台" />);

    expect(screen.getByRole('banner')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 4, name: '工作台' })).toBeInTheDocument();
  });

  it('没有标题时只渲染空页头', () => {
    render(<AppHeader />);

    expect(screen.getByRole('banner')).toBeInTheDocument();
    expect(screen.queryByRole('heading')).not.toBeInTheDocument();
  });
});
