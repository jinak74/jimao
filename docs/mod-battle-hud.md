# JIMAO battle HUD mod format

Add a UTF-8 file named **battle-hud.json** at the active MOD root. Place any
replacement PNG files in the **battle-hud/** directory beside it. Select the MOD
as usual or start JIMAO with **--mod "your folder name"**. The HUD is loaded when
the MOD is activated. Reopen the MOD after changing its files.

The same root layout works in a loose mod and in an imported ZIP. In a
multipart MOD, subsequent parts can override earlier files. A HUD file placed
in the top MOD folder overrides the same relative path from a part.

## Example

Save this as **battle-hud.json**. Add your own **battle-hud/panel.png** to use the
optional panel override. The layout and style in the example also work without
that image.

```json
{
  "version": 1,
  "layout": {
    "dock": "right",
    "panel_width": 280,
    "minimap_size": 152,
    "margin": 12,
    "gap": 8,
    "slots": 3,
    "show_minimap": true,
    "show_resource_strip": true
  },
  "compact": {
    "panel_width": 208,
    "minimap_size": 112,
    "margin": 8,
    "slots": 2
  },
  "wide": {"minimap_size": 172},
  "style": {"accent": "#81C9B9", "opacity": 90},
  "art": {"panel": "battle-hud/panel.png"}
}
```

## Layout

**version** is required and must be **1**. All other sections and fields are
optional. **layout** supplies shared preferences. The game chooses **compact**
or **wide** based on the current HUD viewport and input layout. Values in that
section override individual shared preferences. The built-in layout supplies
any values still unspecified.

Android and browsers with a coarse primary pointer use **compact**. A window
under 900 logical pixels wide or 480 high also uses **compact**. The current
geometry can shorten or omit the minimap when room is needed for controls and
the production queue. The command dock adds pages when its actions cannot fit
on one row.

| Field | Accepted values | Effect |
| --- | --- | --- |
| **dock** | **left**, **right** | Preferred edge for the production dock in layouts with a side dock. |
| **panel_width** | 192–480 | Preferred production panel width. |
| **minimap_size** | 96–320 | Preferred square minimap footprint. |
| **margin** | 0–40 | Preferred inset from the viewport's usable edge. |
| **gap** | 2–24 | Preferred spacing between widgets. |
| **slots** | 2–4 | Preferred column count for the production grid. |
| **show_minimap** | **true**, **false** | Whether to show the minimap. |
| **show_resource_strip** | **true**, **false** | Whether to show the full resource strip. The HUD keeps essential status available. |

Dimensions are logical HUD pixels. The engine fits and clamps preferences to
the viewport, safe areas and touch targets. The built-in controls retain their
actions and input behavior at every viewport size.

## Style and art

**style.accent** accepts a six-digit **#RRGGBB** color. **style.opacity** is a
percentage between 40 and 100 for decorative HUD surfaces.

| Art slot | Purpose |
| --- | --- |
| **map** | Minimap and map viewport frame. |
| **control** | Standard button and control surface. |
| **active** | Selected or active control surface. |
| **panel** | Main HUD panel surface. |
| **queued** | Queued-item surface. |
| **utility** | Secondary controls and utility surface. |

Use a transparent PNG where the underlying UI should remain visible. The game
places controls and labels over the surfaces. Art paths use forward slashes,
start with **battle-hud/**, and may use ASCII letters, digits, dots, underscores,
and hyphens in components. Components start with a letter or digit, and a
path can have up to 240 characters. Asset lookups are case-insensitive. Each
PNG may be up to 2 MiB and 2,048 pixels on either axis. Local file or directory
links are rejected.

If an individual image is missing, cannot be decoded, or fails validation, its
built-in sprite is used. A malformed or unsupported JSON file leaves the
built-in HUD active. The affected file is reported in the game log. JSON files
have a 32 KiB limit.

## 中文速查

把 UTF-8 的 **battle-hud.json** 放在当前 MOD 的根目录，美术放在同级的
**battle-hud/** 目录。松散文件和 ZIP 导入都使用这一目录结构。使用游戏的 MOD
入口选择并启动，修改文件后重新启动该 MOD。

前面的 JSON 可以直接保存使用。**version** 必须是 **1**。**layout** 是通用布局
偏好，触屏或较小窗口采用 **compact**，宽屏采用 **wide**。选定分支只替换它写出的
字段，其余字段继续沿用通用配置或内置值。游戏会根据可用空间限制尺寸并保留控件的
触控区域。

Android、主指针为触屏的浏览器，以及宽度不足 900 或高度不足 480 个逻辑像素的
窗口采用 **compact**。空间不足时，小地图会缩小或收起，生产队列优先保留。
底部命令超出一行时自动分页。

| 字段 | 中文说明 |
| --- | --- |
| **dock** | 生产栏首选位置，可设 **left** 或 **right**。 |
| **panel_width** | 生产栏首选宽度，192–480 逻辑像素。 |
| **minimap_size** | 小地图首选边长，96–320 逻辑像素。 |
| **margin** | HUD 边距，0–40 逻辑像素。 |
| **gap** | 控件间距，2–24 逻辑像素。 |
| **slots** | 生产网格首选列数，2–4 列。 |
| **show_minimap** | 是否显示小地图。 |
| **show_resource_strip** | 是否显示完整资源条。HUD 保留必要的状态信息。 |

**style.accent** 使用 **#RRGGBB**，**style.opacity** 使用 40–100 的百分比。
**art** 可替换 **map** 小地图框、**control** 普通控件、**active** 选中控件、
**panel** 面板、**queued** 队列状态和 **utility** 辅助控件。

贴图路径以 **battle-hud/** 开头，只能指向此 MOD 中的 PNG。每张最多 2 MiB，
宽和高均不超过 2,048 像素。配置文件最多 32 KiB。个别贴图无效时使用对应的内置
贴图。配置格式错误或版本不受支持时，游戏使用内置 JIMAO 战场 HUD 并记录原因。
