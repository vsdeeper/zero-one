import { defineConfig } from 'oxlint';

export default defineConfig({
  ignorePatterns: [
    'dist',
    'coverage',
    'src-tauri',
    'node_modules',
    'src/lib/api/bindings',
    'src/constants/generated',
    '*.config.*',
  ],
  // react、import 非默认插件，需显式启用；写入即覆盖默认插件集
  plugins: ['react', 'import', 'typescript'],
  options: {
    // 类型感知规则由 tsgolint 后端（内嵌 TS 7.0）执行
    typeAware: true,
  },
  rules: {
    'react/rules-of-hooks': 'error',
    'react/only-export-components': ['warn', { allowConstantExport: true }],
    'import/no-cycle': ['error', { ignoreExternal: true }],
  },
  overrides: [
    {
      files: ['**/*.{ts,tsx}'],
      env: { browser: true },
    },
    {
      files: ['scripts/**/*.mjs'],
      env: { node: true },
    },
    {
      // 横切层与功能之间只允许单向：features 可依赖 components/lib，
      // 反向与功能间横向依赖一律禁止；页面映射只留在组合根 App.tsx。
      files: [
        'src/components/**/*.{ts,tsx}',
        'src/lib/**/*.{ts,tsx}',
        'src/features/**/*.{ts,tsx}',
      ],
      rules: {
        'no-restricted-imports': [
          'error',
          {
            patterns: [
              {
                group: ['@/features/**'],
                message: 'features 只能被组合根（App）引用；页面内私有组件请用相对路径就近放置',
              },
            ],
          },
        ],
      },
    },
    {
      // 全局共享层位于最底层：只依赖第三方库、生成的类型绑定与彼此，避免反向依赖与循环
      files: ['src/types/**/*.ts', 'src/constants/**/*.ts', 'src/utils/**/*.ts'],
      rules: {
        'no-restricted-imports': [
          'error',
          {
            patterns: [
              {
                group: ['@/features/**', '@/components/**', '@/lib/**', '!@/lib/api/bindings/**'],
                message: 'src/types、constants、utils 只能引用第三方库、@/lib/api/bindings 与彼此',
              },
            ],
          },
        ],
      },
    },
  ],
});
