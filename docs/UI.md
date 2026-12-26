# Copilot UI Guide

Use the [shared web styles](../apps/web/src/assets/styles/main.css) for the web app and the Linux and Android shells. Choose a token by its purpose so that a control works across themes and accents.

## Colors

In Appearance, people can choose Light, Dark or System. System follows the device. These are the colors for the default blue accent.

| Use | Light | Dark |
| --- | --- | --- |
| Canvas | `#FFFFFF` | `#0F1B33` |
| Sidebar, dialog footer and code | `#FAF6EE` | `#16243F` |
| Message bubble, chip and hover | `#F3EDE2` | `#1F3050` |
| Line | `#E6DED0` | `#2C3E63` |
| Text | `#16213A` | `#F1F5FD` |
| Muted text | `#55617A` | `#A6B3CC` |
| Accent | `#2F5FD6` | `#8CB4FF` |
| Accent on hover | `#2550BD` | `#A9C7FF` |
| Text on accent | `#FFFFFF` | `#0F1B33` |
| Selected row | `#E8EEFC` | `#22365C` |
| Danger | `#B42318` | `#FF8A80` |
| Attention border | `#F29A1F` | `#F5C26B` |
| Attention text | `#8F5106` | `#F5C26B` |
| Attention background | `#FDF0DA` | `#3A3320` |
| Success text | `#16794C` | `#6EE7B7` |
| Success background | `#E3F3EA` | `#183A35` |
| Dialog backdrop | `rgba(22,33,58,0.42)` | `rgba(0,0,0,0.6)` |

The accent choices are Blue `#2F5FD6`, Orange `#C2410C`, Green `#15803D`, Teal `#0F766E`, Violet `#7C3AED`, Pink `#BE185D` and Slate `#475569`. Other accents tint selected rows with 12% of the chosen accent over the canvas. Always pair status color with text.

## Type

Use Outfit for the product name and page and card headings. Use Inter for interface text and conversation prose. Write labels, buttons and headings in title case. Preserve the spelling and case of user content and model names.

| Text | Size at Default Zoom |
| --- | --- |
| Body | 14 px |
| Answers | 15 px with 1.65 line height |
| Labels and details | 12 px |
| Code | 13 px in the system monospace font |

## Shapes and Sizes

Use thin borders and reserve shadows for floating elements. Round the corners of buttons, fields, chips and rows by 6 px. Use 8 px for cards, bubbles and code blocks. Avatars and Send are circles.

| Desktop Element | Size at Default Zoom |
| --- | --- |
| Sidebar | 264 px wide |
| Sidebar row or button | 32 px high |
| Single-line field | 34 px high |
| Filter chip | 24 px high |

Give each area one primary action. Give secondary actions a border and destructive actions red text. Keep a visible keyboard focus indicator. On touch screens, enlarge primary controls to at least 40 px high and allow long labels to wrap.

## Layout and Interaction

- The sidebar lists assistants and agents. Keep the account at the bottom. Follow [ADR-017](./adr/017-lasting-chats.md) for the main thread, thread lists and navigation.
- Center the conversation in one column. Put the person's messages in bubbles at the right and leave answers on the canvas. Keep folded reasoning and tool calls together when there is room. Keep source links, memories and thread references with their answer.
- Show a pending tool call in an amber-bordered card. Keep its decision buttons visible. The main thread never offers approval for the entire thread.
- In the composer, use a paperclip for Attach Files. Copy uses two overlapping pages. Keep the model beside Send and reasoning in Request Settings.
- On phones, open short choices along the bottom. Let long lists scroll inside the sheet. Memory and Search fill the screen. Back or Escape closes the topmost layer first and returns focus to its opener.
- On Activity and Memory, show each choice as a filter chip. Clearing one filter leaves the other filters in place.
