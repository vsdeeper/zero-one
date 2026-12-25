---
description: pnpm 或 npm 拉包长时间无进度、超时或需要临时换镜像时读取
paths:
  - 'package.json'
  - 'pnpm-lock.yaml'
---

# 前端依赖下载卡住

仓库不提交国内镜像（避免 CI 国外 runner 被迫走国内源）。本机 `pnpm` 拉包若长时间无进度、`.partial` 为 0 字节或反复超时，应立刻中止，在**当前 shell 临时**换镜像重试，不要干等；成功后不必把镜像写进项目。

当前会话 `npm config set registry https://registry.npmmirror.com`（或本机已装的 `nrm use taobao`）；勿新增项目根 `.npmrc` 的 registry。
