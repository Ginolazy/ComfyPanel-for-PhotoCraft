# Changelog

All notable changes to ComfyPanel for PhotoCraft will be documented in this file.

## [1.1.0] - 2026-12-07

• Auto-Launch & Restart Prompt for PhotoCraft:
  - Automatically launches PhotoCraft with `--control 44600` on startup if not running, and prompts to restart PhotoCraft if already running without the control port.
  - Allowed `wss:` connections in CSP for realtime services, and bundled `README_macOS.txt` into macOS DMG releases.

• 自动拉起与重启提示优化：
  - 启动 ComfyPanel 时若 PhotoCraft 未运行则自动以 `--control 44600` 拉起；若已运行但未开启控制端口，弹窗询问是否重启以建立连接。
  - 修复 CSP 拦截 `wss:` 连接的问题，并在 macOS DMG 安装包中附带 `README_macOS.txt`。

## [1.0.1] - 2026-12-04

• Selection Layer Mask Setting on Placement:
  - Changed placing results with an active selection to not add a layer mask by default, and added the **Auto-Add Layer Mask from Selection** toggle in Global Settings.

• 选区插回图层蒙版设置：
  - 将有选区时插回结果改为默认不自动添加图层蒙版，并在全局设置中新增「有选区时添加图层蒙版」开关。
