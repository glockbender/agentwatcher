[← Agent Watch](../../README.md)

# Make it yours

Everything Agent Watch draws can be changed: every colour and every animation of the widget, the
menu bar icon and the menu, separately for light and dark mode — and what a row shows, the order
of the rows and the size. It is all in one window: **Settings…** in the menu, or `⌘,` while the
menu or a window of Agent Watch is open. Every change shows at once, on the widget itself.

## Themes

A theme holds every colour and animation. The built-in one is called Default; the first change
you make copies it into a theme of your own, so Default stays as it was.

<img src="../images/clip-theme.avif" alt="In the theme editor, the waiting lamp's second colour is set to red and the working lamp's cycle to the shortest; the lamp in the widget and the samples beside the settings change at once" width="800">

Open **Settings… → Appearance → Edit Theme**. The theme editor changes:

- **The widget's panel:** background colour, material — glass or clear glass on macOS 26, frosted
  or solid — and opacity.
- **Each of the eleven lamps:** its colour, its motion (none, dim, or a fade into a second colour)
  and how long one cycle takes.
- **The menu bar icon and the menu's marks:** their own colours and motion, or matched to the
  lamps; for the sphere, its halo, sway and swell.
- **Other colours:** the timers, the highlight outline, secondary text and warnings.
- **Timing:** how long the highlight lasts, how soon a row's card opens, how far lamps dim, and
  the waiting beacon’s size and position.

A change goes into light mode, dark mode, or both. A theme is a JSON file: **Export…** one to
share it, **Import…** one somebody shared, or edit the file by hand. Glass chosen on an older macOS
is drawn frosted.

| Default, dark mode | Default, light mode | A theme of your own |
|---|---|---|
| <img src="../images/look-dark.png" alt="Default theme in dark mode: blue panel" width="250"> | <img src="../images/look-light.png" alt="Default theme in light mode: light grey panel" width="250"> | <img src="../images/look-own.png" alt="A custom theme: dark navy panel and pastel lamps" width="250"> |

<img src="../images/clip-light.avif" alt="Choosing Light in Appearance recolours the widget at once, and choosing a theme of one's own turns it pink" width="800">

## Rows

Choose and reorder what a row shows: elapsed time, lamp, agent, a problem mark, name, project,
branch, model, where it runs, which Codex subagent it is, running work, context size, memory and CPU. In **Settings… → Widget →
Rows**, tick a part and drag it into place. Drag an edge of the widget to make it wider or
narrower; a name too long for its row is shortened in the middle. When that is not enough, the row
leaves out the words beside the name first and symbols last.

<img src="../images/clip-resize.avif" alt="Dragging the widget's left edge widens it until every name fits; dragging it back shortens the long names again" width="800">

<img src="../images/clip-rows.avif" alt="Unticking row parts one by one leaves every row with a lamp and a name; ticking Branch and Model then adds the branch and the model" width="800">

## Order

Choose the order in **Settings… → Widget**. Three orders are ready to use: arrival (rows never move by themselves), by state, and by recent
activity. **By blocks** is the one you arrange: drag the Active, Inactive, Broken and Closed blocks
into the order you want.

<img src="../images/clip-order.avif" alt="Choosing By state puts the session that needs you first; choosing By blocks and dragging the Closed block above Active puts the closed session at the top" width="800">

## Size

From 50% to 200%, in **Settings… → Appearance**.

<img src="../images/clip-size.avif" alt="Choosing 125% makes the widget bigger at once, 75% smaller, and 100% brings it back" width="800">
