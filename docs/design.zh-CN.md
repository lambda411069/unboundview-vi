# UnboundView VI 技术设计

目标：为 **GTA VI 1.0.2.1（`game_scarlett_master.exe`，PengVIn 原生 Linux 运行）** 提供一个可独立控制的自由视角：相机脱离玩家，不受玩家状态、载具、第一人称、过场、photo mode 或引擎内部镜头切换影响，同时适配 PengVIn。

## 1. 结论

**不建议把“用 CE 找到相机地址然后修改内存”作为实现主体。** 它可以做定位和验证，但只修改单个相机矩阵不足以形成稳定、完整的自由视角。

UnboundView VI 采用四层组合：

1. **原生脚本相机**：作为正常路径，提供 FOV、场景剔除/流式加载所需的相机对象；
2. **native watch 拦截**：阻止游戏脚本切走相机或停止脚本相机渲染；
3. **最终 3D 视图接管**：在最终视图评估函数之后直接改写渲染使用的 64 字节视图变换，绕过一切脚本/引擎内部的相机选择；
4. **流式聚焦 + 输入独占**：让场景围绕自由相机加载，并保证键鼠/手柄只驱动相机。

## 2. 为什么不是 CE 单地址

- 该游戏在 PengVIn 下是原生 Linux 进程（no-wine）。Cheat Engine 是 Windows 工具，不能直接附加；即使使用 `scanmem`、`gdb` 或 `process_vm_readv` 等外部扫描工具，问题也没有解决。
- 最终相机矩阵全局位于 `title_image_base + 0xA02CF40`，格式是三行基向量（`right, forward, up`）加 packed position。这个地址可以通过扫描最终相机坐标/朝向找到。
- 但游戏每帧都会重写这个矩阵；只改它不能控制**脚本相机/过场相机的 active 状态**，也不能让场景流式加载、LOD、剔除、阴影、反射和音频监听器跟随新相机。用户可能看到相机在远处，但世界仍围绕玩家加载和剔除。
- 如果只写矩阵缓存，过场或引擎内部镜头切换仍可能重新决定“谁是当前相机”，导致视角闪烁或被切回。

更合适的位置是最终渲染视图的出口，以及相机管理器的正常脚本接口。

## 3. 实现结构

### 3.1 脚本相机

使用标题原生的 `CAMERA::CREATE_CAMERA`、`SET_CAM_COORD`、`SET_CAM_ROT`、`SET_CAM_FOV`、`SET_CAM_ACTIVE`、`RENDER_SCRIPT_CAMS` 和 `DESTROY_CAM`：

- 创建时临时把标题的“允许创建脚本相机”标志置 1，并在调用后恢复；
- 每 tick 写入自由相机位姿与 FOV，重新断言 active 和 script-cams rendering；
- 相机被标题销毁时重新创建；
- 创建失败时仍然继续用最终视图层工作，并按退避重试。

脚本相机使游戏能按正常路径更新视点相关的剔除、流式加载、阴影/反射等系统。

### 3.2 native watch

注册 PengVIn ABI 1.6 的 native watch，监视：

- `SET_CAM_ACTIVE`
- `SET_CAM_ACTIVE_WITH_INTERP`
- `RENDER_SCRIPT_CAMS`
- `STOP_RENDERING_SCRIPT_CAMS_USING_CATCH_UP`
- `_STOP_RENDERING_SCRIPT_CAMS_USING_BLEND`

只跳过真正会切走或停止相机的调用：

- 激活其他相机、停止渲染 script camera：跳过；
- 反激活其他相机、`RENDER_SCRIPT_CAMS(true)`：放行；
- 混合到其他相机：跳过。

这尽量不改变游戏脚本的其他相机状态。

边界：native watch 只能覆盖经过脚本解释器的调用。引擎 C++ 内部直接切相机、动画相机、过场导演可能不会经过这些 native。因此需要最终视图层。

### 3.3 最终 3D 视图接管

在标题可执行文件中：

- 最终视图评估函数：**RVA `0xF603F0`**；
- 它只有一个直接调用者：**RVA `0xC6CAFB`**；
- 调用者随后会读取返回结构中的 FOV 并交给渲染流程；
- 该函数的输出是 64 字节视图变换：三行各 16 字节的基向量（每行前三个 float 为轴，第四个 float 另有用途），随后是 packed position。

模组在 `0xF603F0` 入口安装 ABI 1.6 detour 链：

1. 调用原函数或链上的前一个实现；
2. 如果自由相机 active 且设置允许，读取输出 64 字节；
3. 检查三行是否近似正交单位基，避免修改非相机矩阵；
4. 用自由相机 basis 替换三行（保留每行第 4 个 float），位置按标题的 packed cell 规则写回；
5. 用参考旋转匹配当前相机轴到视图行；无法匹配时回退到 `[right, forward, up]` 固定行序。

这一层只改视图基向量和位置，标题自己的投影、视口、淡化、渲染目标和后处理都保留。渲染线程的最终 3D 相机因此来自自由相机，不管这个相机是由脚本、过场、photo mode、第一人称还是引擎内部逻辑产生的。

### 3.4 流式聚焦

- 设置聚焦：`+0x275FF60`，参数为 16 字节对齐的 position Float4 与 velocity Float4；
- 清除聚焦：`+0x5885500`。

自由相机 active 时每 tick 调用设置聚焦；关闭时清除。调用前校验入口字节；不匹配就禁用该子功能并记录日志。

### 3.5 输入与状态

- 启动器热键动作 `toggle`，默认 **F8**，同时注册默认手柄 chord（LB+R3），可在 PengVIn 的模组设置中重绑定；
- 激活时调用 `host.input.focus(true)`，每帧 `block_title(BLOCK_KEYBOARD | BLOCK_MOUSE | BLOCK_ALL_PAD)`，并隐藏光标；
- `on_key` 在 active 时消费按键，Esc 额外触发关闭；
- `on_mouse` 消费鼠标并累积增量；
- `on_gamepad` 消费整个手柄并把摇杆/扳机数据传给相机；
- 不读取或修改玩家实体；不移动、冻结、传送玩家。

## 4. 偏移与版本保护

实现中的硬编码偏移/字节针对 **1.0.2.1**：

| 内容 | RVA |
| --- | --- |
| 最终视图评估 | `0x00F603F0` |
| 最终视图直接调用点 | `0x00C6CAFB` |
| streaming focus 设置 | `0x275FF60` |
| streaming focus 清除 | `0x5885500` |
| 脚本相机创建门（零初始化数据） | `0x0AB7F998` |
| `RENDER_SCRIPT_CAMS` 原生处理函数（构建 sanity check） | `0x3CD5EE0` |
| 自由相机矩阵全局（只用于辨识/说明，不直接写） | `0xA02CF40` |

运行时保护：

- 最终视图 19 字节 prologue 逐字节匹配后才安装 detour；
- focus/clear focus 入口字节匹配后才启用；
- 只有 PE timestamp 为 `1794606036` 时才使用脚本相机创建门这个内部偏移；
- 相机原生 HASH 在调用前通过 `natives.exists` 检查；
- 退出时释放脚本相机、清除聚焦、释放输入和光标状态。

`tools/verify_title.py` 可以在启动前检查 PE timestamp、函数 prologue、唯一调用点、处理函数入口和创建门地址。

## 5. 设置

| setting | 作用 | 默认 |
| --- | --- | --- |
| `move_speed` | 移动速度（m/s） | 8 |
| `look_sensitivity` | 鼠标/右摇杆灵敏度倍率 | 1.0 |
| `script_camera` | 是否创建并驱动脚本相机 | true |
| `guard_switches` | 是否拦截切相机/停渲染的脚本调用 | true |
| `view_override` | 是否改写最终视图 | true |
| `focus_streaming` | 是否更新流式聚焦 | true |
| `show_hud` | 是否显示 HUD | true |

关闭 `script_camera` 会进入纯最终视图模式：不创建脚本相机、不注册相机切换监视，只做输入、最终视图改写和聚焦。适合排查脚本相机相关的兼容问题，但 FOV 不受自由相机控制，阴影/反射等辅助相机也更可能跟随标题自己的相机。

## 6. 与需求的对应

- **把相机从主角摘出来**：自由相机是独立的世界坐标位姿，不 attach 到任何实体；玩家完全不动。
- **任意 3D 界面**：所有经过主 3D 视图评估的渲染都被改写，包括过场、photo mode、第一人称、载具等。单独走另一套 3D 渲染的界面（例如独立的 2D 地图渲染）不保证。
- **不受游戏状态、主角状态限制**：相机控制不读取玩家状态；脚本相机被销毁会重建，切换/停渲染调用被拦截。
- **过场不受限**：最终视图每帧在标题评估之后改写，脚本切换调用还有 watch 层。
- **独立控制**：输入 focus、每帧 block、输入回调消费共同保证键鼠/手柄不驱动角色。
- **适配 PengVIn**：原生 ABI v1.6 模组，使用启动器的 Mods 文件夹、热键编辑器、设置页、日志、overlay、输入和钩子接口。

## 7. 验证与限制

已验证：

- `cargo test --release`：基向量约定、packed position、视图行替换、第 4 float 保留、异常输入拒绝、行序映射；
- `pengvin-mod check`：宿主可调用 `pengvin_mod_entry`；
- `tools/verify_title.py`：当前目标标题的偏移、字节和时间戳匹配；
- 发布共享库会剥离调试信息，防止构建环境路径进入产物。

本次发布准备**没有在运行中的标题上做实机验证**。需要在具备 GPU/显示环境的机器上完成实机测试（见 `docs/testing.md`），尤其是：

- 过场/脚本相机切换时最终视图是否持续覆盖；
- 输入 focus、block、光标隐藏和手柄 chord 的交互；
- 脚本相机创建门和 focus 函数在实际标题中的行为。

已知限制：

- 相机控制依赖标题脚本 tick；完全停止脚本 tick 的加载画面没有可控制的 3D 视图。
- FOV 需要脚本相机。
- 使用其他替换脚本解释器的模组时，native watch 可能被系统结束；最终视图覆盖仍然工作，但脚本相机保护会减弱。
- 某些过场脚本可能等待相机状态；必要时关闭 `Block camera switches` 或 `Script camera`。

## 8. 参考与致谢

- PengVIn 模组 ABI、native watch、detour 链、输入与 overlay API；
- PengVIn 的 camera flight、view phase、`wasted-extender` 已验证的脚本相机用法与相机切换研究；
- 标题原生目录和 C++ 相机 wrapper 用于确认 native hash 与参数布局；
- 本项目由“大肥鱼”生成。
