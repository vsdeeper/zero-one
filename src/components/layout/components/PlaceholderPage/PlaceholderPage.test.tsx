import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import PlaceholderPage from './PlaceholderPage';

describe('PlaceholderPage', () => {
  it('展示传入的标题', () => {
    render(<PlaceholderPage title="建设中的页面" />);
    expect(screen.getByText('建设中的页面')).toBeInTheDocument();
  });

  it('未传标题时使用默认文案', () => {
    render(<PlaceholderPage />);
    expect(screen.getByText('页面建设中')).toBeInTheDocument();
  });
});
