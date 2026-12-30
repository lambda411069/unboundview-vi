# 实机测试清单

本仓库的发布准备环境没有运行中的标题，以下项目需要在有 GPU/显示的机器上验证。测试时请附上 `<mods-folder>/.pengvin/logs/unboundview-vi.log`。

## 1. 静态检查

```sh
cargo test --release
./scripts/build.sh
python3 tools/verify_title.py /path/to/game_scarlett_master.exe
```

预期：

- 单元测试全部通过；
- `tools/verify_title.py` 显示 `result: compatible`；
- 日志中没有 title timestamp、函数字节、native 缺失或 hook 冲突的告警。

## 2. 安装检查

1. 把 `dist/unboundview-vi/` 复制到 mods 文件夹，或者运行 `./scripts/install.sh`；
2. 打开 PengVIn → Mods，确认 **UnboundView VI** 已启用且没有报错；
3. 确认日志中有 `unboundview-vi: ready` 和脚本相机创建相关行。

## 3. 功能检查

- [ ] **普通步行**：按 F8 激活；相机不再跟随玩家，WASD/鼠标可移动和转向；玩家不跟着相机移动。
- [ ] **第一人称 / 瞄准**：切到第一人称后，自由相机仍保持独立；可随时退出并恢复正常视角。
- [ ] **载具**：上/下车、驾驶中按 F8，相机不被重置；退出后回到正常载具镜头。
- [ ] **死亡 / 倒地**：玩家倒地或死亡时相机保持自由，玩家状态不被改动。
- [ ] **过场**：在任务过场、剧情影院或脚本相机切换时，视角仍被自由相机接管；退出后过场继续正常。
- [ ] **photo mode**：进入/退出 Photo Mode；自由相机和原 Photo Mode 的交互不互相破坏。
- [ ] **菜单/暂停**：在暂停菜单、地图和设置界面激活/退出，键盘鼠标仍能正常退出。
- [ ] **输入隔离**：激活期间按 WASD、空格、Ctrl、Shift、鼠标左键/右键不应驱动角色。
- [ ] **鼠标视角**：指针隐藏；鼠标移动方向符合预期；滚轮调整 FOV。
- [ ] **手柄**：LB+R3 切换；右摇杆视角、左摇杆移动、RT/LT 升降。若 chord 冲突，尝试重绑定。
- [ ] **退出与重入**：多次 F8/Esc 切换，不出现输入焦点泄漏、光标异常或视角卡死。
- [ ] **FOV**：仅开启 Script camera 时滚轮生效；关闭 Script camera 后滚轮不改变标题 FOV，但视角仍可移动。
- [ ] **远距离移动**：飞到远离玩家的区域，确认流式加载/剔除仍跟随自由相机；若未加载，检查日志中 focus 是否可用、`Stream around camera` 是否开启。

## 4. 与设置相关的回归

- [ ] 关闭 `Block camera switches`，过场是否更稳定；
- [ ] 关闭 `Script camera`，纯最终视图模式是否仍能移动；
- [ ] 关闭 `Stream around camera`，确认不会影响相机本身；
- [ ] 关闭 `Show HUD`，HUD 是否隐藏；
- [ ] 重新绑定 toggle 热键，确认新按键能激活/退出。

## 5. 日志中的异常

- native watch 注册失败或数量少于 5；
- final-view evaluator/streaming focus 字节不匹配；
- script camera 创建失败或被标题销毁后无法重建；
- 每帧脚本相机调用失败；
- 输入 focus 被其他模组占用。

## 6. 目前未验证的项目

- 当前版本没有在本文档的发布准备环境中实机运行；
- 不能仅凭静态检查保证过场脚本不会被“Block camera switches”触发的状态等待影响；
- 其他会替换脚本解释器的模组可能导致 native watch 被结束；
- 不同 Linux/GPU/启动器版本的输入焦点与手柄行为可能不同。
