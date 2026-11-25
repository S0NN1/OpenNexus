---
name: OpenNexus Studio
description: The desktop editor for the iCUE Nexus strip, where the names you give are punched label tape.
colors:
  tape-saffron: "#F2A93B"
  tape-on-saffron: "#1B1306"
  tape-teal: "#2F7F78"
  tape-indigo: "#4D5BCF"
  tape-brick: "#B4472F"
  tape-graphite: "#6B6860"
  tape-on-hue: "#FFFFFF"
  tape-neutral: "#504B44"
  tape-on-neutral: "#F1EFE9"
  tape-neutral-light: "#C2BBAE"
  tape-on-neutral-light: "#1D1D1F"
  accent: "#5B7CFF"
  accent-hover: "#7390FF"
  accent-light: "#3D63F5"
  accent-hover-light: "#2F52DB"
  bg-canvas: "#181715"
  bg-surface: "#211F1C"
  bg-surface-raised: "#2C2A26"
  bg-sidebar: "#1B1A17"
  bg-control: "#35332F"
  bg-control-hover: "#3F3D38"
  bg-selected: "#26335C"
  separator: "#3A3834"
  text-primary: "#F4F1EA"
  text-secondary: "#A8A399"
  text-tertiary: "#757069"
  bg-canvas-light: "#F6F4EF"
  bg-surface-light: "#FFFDF9"
  bg-sidebar-light: "#EDEAE3"
  bg-control-light: "#E7E3DB"
  bg-control-hover-light: "#DBD6CC"
  bg-selected-light: "#DCE6FF"
  separator-light: "#D5D0C6"
  text-primary-light: "#1F1D1A"
  text-secondary-light: "#625D56"
  text-tertiary-light: "#8C877F"
  success: "#32D74B"
  success-light: "#248A3D"
  warning: "#FFB340"
  warning-bg: "#3A2C12"
  warning-light: "#B25000"
  warning-bg-light: "#FFF4E0"
  danger: "#FF453A"
  danger-light: "#D70015"
  scrim: "#00000085"
  scrim-light: "#00000052"
  strip-bg: "#0C0C0E"
  strip-button: "#1F2024"
  strip-button-pressed: "#34363D"
  strip-text: "#F2F2F5"
  strip-text-secondary: "#9C9CA3"
  strip-accent: "#5B7CFF"
typography:
  large-title:
    fontFamily: "Inter, sans-serif"
    fontSize: "26px"
    fontWeight: 600
    lineHeight: "32px"
    letterSpacing: "-0.4px"
  title:
    fontFamily: "Inter, sans-serif"
    fontSize: "20px"
    fontWeight: 600
    lineHeight: "26px"
    letterSpacing: "-0.2px"
  headline:
    fontFamily: "Inter, sans-serif"
    fontSize: "15px"
    fontWeight: 600
    lineHeight: "20px"
    letterSpacing: "-0.1px"
  body:
    fontFamily: "Inter, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: "18px"
    letterSpacing: "0px"
  callout:
    fontFamily: "Inter, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: "16px"
    letterSpacing: "0px"
  caption:
    fontFamily: "Inter, sans-serif"
    fontSize: "11px"
    fontWeight: 400
    lineHeight: "14px"
    letterSpacing: "0.1px"
  tape-page:
    fontFamily: "Barlow Condensed, sans-serif"
    fontSize: "20px"
    fontWeight: 700
    letterSpacing: "2px"
  tape-nav:
    fontFamily: "Barlow Condensed, sans-serif"
    fontSize: "15px"
    fontWeight: 700
    letterSpacing: "2px"
  tape-panel:
    fontFamily: "Barlow Condensed, sans-serif"
    fontSize: "16px"
    fontWeight: 700
    letterSpacing: "2px"
  tape-card:
    fontFamily: "Barlow Condensed, sans-serif"
    fontSize: "13px"
    fontWeight: 700
    letterSpacing: "1px"
rounded:
  none: "0px"
  tape: "3px"
  xs: "4px"
  sm: "6px"
  md: "8px"
  lg: "12px"
  xl: "16px"
  full: "999px"
  strip-button: "8px"
  strip-art: "4px"
spacing:
  xxs: "2px"
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
  xxl: "32px"
  xxxl: "48px"
  strip-slot: "100px"
  strip-gap: "8px"
  strip-inset: "8px"
components:
  button-primary:
    backgroundColor: "{colors.tape-saffron}"
    textColor: "{colors.tape-on-saffron}"
    typography: "{typography.body}"
    rounded: "{rounded.md}"
    padding: "5px 12px"
    height: "28px"
  button-secondary:
    backgroundColor: "{colors.bg-control}"
    textColor: "{colors.text-primary}"
    typography: "{typography.body}"
    rounded: "{rounded.md}"
    padding: "5px 12px"
    height: "28px"
  button-secondary-hover:
    backgroundColor: "{colors.bg-control-hover}"
  segmented:
    backgroundColor: "{colors.bg-control}"
    rounded: "{rounded.md}"
    padding: "2px"
    height: "28px"
  segmented-option:
    textColor: "{colors.text-secondary}"
    rounded: "{rounded.sm}"
    height: "24px"
  segmented-option-selected:
    backgroundColor: "{colors.tape-saffron}"
    textColor: "{colors.tape-on-saffron}"
    rounded: "{rounded.sm}"
    height: "24px"
  switch-off:
    backgroundColor: "{colors.bg-control-hover}"
    rounded: "{rounded.full}"
    width: "34px"
    height: "20px"
  switch-on:
    backgroundColor: "{colors.tape-saffron}"
    rounded: "{rounded.full}"
    width: "34px"
    height: "20px"
  input:
    backgroundColor: "{colors.bg-control}"
    textColor: "{colors.text-primary}"
    typography: "{typography.body}"
    rounded: "{rounded.md}"
    height: "28px"
  card:
    backgroundColor: "{colors.bg-surface}"
    rounded: "{rounded.lg}"
    padding: "16px"
  nav-item:
    textColor: "{colors.text-primary}"
    typography: "{typography.body}"
    rounded: "{rounded.md}"
    height: "34px"
  nav-item-hover:
    backgroundColor: "{colors.bg-control}"
  tape-page:
    backgroundColor: "{colors.tape-teal}"
    textColor: "{colors.tape-on-hue}"
    typography: "{typography.tape-page}"
    rounded: "{rounded.tape}"
    padding: "8px 12px"
  tape-live:
    backgroundColor: "{colors.tape-saffron}"
    textColor: "{colors.tape-on-saffron}"
    typography: "{typography.tape-card}"
    rounded: "{rounded.tape}"
    padding: "5px 8px"
  tape-neutral:
    backgroundColor: "{colors.tape-neutral}"
    textColor: "{colors.tape-on-neutral}"
    typography: "{typography.tape-panel}"
    rounded: "{rounded.tape}"
    padding: "6px 10px"
---

# Design System: OpenNexus Studio

## Overview

**Creative North Star: "The Labelled Desk"**

The studio is the person's own desk, labelled the way people label a desk: with a handheld label maker. Every name the person gives (a page they are on, a screen they built, the element they are editing) is punched in condensed, tracked capitals onto a short strip of coloured vinyl tape. Everything else stays quiet: warm charcoal surfaces in the dark theme, warm paper in the light one, Inter at small desktop sizes, flat cards with hairline edges.

Colour does two jobs and no others. Each page owns one tape hue, so the person finds a page by its colour before reading its name. Saffron, the Editor's hue, also marks what is on, chosen or about to run: the primary action, a switch that is on, the selected segment, the screen being edited and shown live. Indigo, the older accent, keeps the plumbing roles (links, sliders, focus of text selection, drag and drop targets).

The strip preview is the exception to the studio's language. It is drawn exactly as the device will draw it, by the strip renderer, and tape never touches it. The strip is always a dark bar; its look follows the theme setting: the standard greys with *Follow system*, saffron outlines, pressed fill and page dot with *Light*, a deeper black with a quiet blue outline with *Dark*, and a custom theme's `[strip]` colours.

**Key Characteristics:**
- Label tape names things the person owns; plain Inter names everything else.
- One tape hue per page: saffron Editor, teal Libraries, indigo Import & Export, brick Plugins, graphite Device.
- Saffron fill with near-black ink for on, chosen and run; never saffron text on a surface.
- Warm neutrals in both themes; flat surfaces with 1 px separators.
- The strip preview is always dark and untaped; only the theme setting changes its accents.

## Colors

A warm, near-neutral desk with five vinyl tape hues and one indigo for interaction plumbing.

### Primary
- **Saffron Tape** (tape-saffron): the Editor's tape and the system's "on" colour. Fills the primary button, the on track of every switch, the selected option of a segmented control, and the current screen card's name tape. Always a fill, always with **Saffron Ink** (tape-on-saffron, about 9:1) on it, identical in both themes.

### Secondary
- **Interface Indigo** (accent; accent-light in the light theme): hyperlinks, text selection, info notices, the dragged-screen insert bar, canvas drop targets and the replace outline. Hover darkens or lightens via accent-hover. bg-selected is its quiet tint for egui's active widget state.

### Tertiary
- **Page Tapes**: Lagoon Teal (tape-teal, Libraries), Ribbon Indigo (tape-indigo, Import & Export), Fired Brick (tape-brick, Plugins), Graphite (tape-graphite, Device). Each carries white ink (tape-on-hue, 4.7:1 to 5.7:1). They appear only as the page's title tape, its sidebar tape when current, and its sidebar icon tint.
- **Neutral Tape** (tape-neutral / tape-neutral-light, with tape-on-neutral ink): names that are not live, such as the other screen cards and the inspector's element title.

### Neutral
- **Warm Charcoal / Warm Paper** (bg-canvas, bg-canvas-light): the central page area.
- **Sidebar** (bg-sidebar, bg-sidebar-light): the 232 px navigation column, a step off the canvas.
- **Surface** (bg-surface, bg-surface-raised and light equivalents): cards, windows, the inspector panel.
- **Control** (bg-control, bg-control-hover): text fields, secondary buttons, segmented tracks, hover rows.
- **Separator** (separator): every 1 px card edge, window stroke and divider.
- **Text** (text-primary, text-secondary, text-tertiary): body, captions and section labels, disabled and placeholder.
- **Status** (success, warning with warning-bg, danger): status dots, notices, destructive menu items; never decoration.
- **Strip** (strip-bg, strip-button, strip-button-pressed, strip-text, strip-text-secondary, strip-accent and the strip dot and track alphas): the device preview only. Their token values are the same in both studio themes; the Light and Dark strip looks (`themes/light-strip.toml`, `themes/dark-strip.toml`) and custom themes override them.

### Named Rules
**The Fill-Not-Text Rule.** Saffron is a fill with its own dark ink. As text or an outline on the light canvas it reads about 2:1, so it is never used that way; where a saffron mark must sit on the light sidebar (the Editor icon) it is darkened 35 % toward black to reach about 4:1.

**The One Page, One Hue Rule.** A page's tape hue appears on that page's title, its sidebar icon and, when current, its sidebar tape. A new page gets a new tape token rather than borrowing another page's hue.

**The Untaped Strip Rule.** No tape is drawn on the strip, and nothing from the studio's palette except what the strip look borrows on purpose: the Light look's saffron outline, pressed fill and page dot. The strip draws only strip-* colours (as the active look sets them), and its selection outline in the editor is strip-text.

## Typography

**Body Font:** Inter (Regular 400 and SemiBold 600, embedded), with egui's fonts as symbol fallbacks
**Label Font:** Barlow Condensed Bold (700, embedded), for tape only

**Character:** Inter carries the work quietly at desktop sizes; Barlow Condensed in tracked capitals is the label maker's punch, and it appears nowhere but on tape.

### Hierarchy
- **Large title** (600, 26/32 px, -0.4 px): reserved in the ramp; page titles are now tape.
- **Title** (600, 20/26 px, -0.2 px): dialog and empty-state headings, egui's Heading style.
- **Headline** (600, 15/20 px, -0.1 px): group headings such as "Screens" and "Add to strip".
- **Body** (400, 13/18 px): everything readable, buttons and fields included.
- **Callout** (400, 12/16 px): secondary details and monospace snippets.
- **Caption** (400, 11/14 px, 0.1 px): subtitles under tapes, hints, and section labels above control groups (drawn strong in text-secondary, sentence case).
- **Tape** (Barlow Condensed 700, uppercase, tracking 10 % of size rounded): 20 px page title, 16 px inspector and overview titles, 15 px current sidebar item, 13 px screen cards.

### Named Rules
**The Punched Name Rule.** Tape type is only for names the person sees as theirs or uses to navigate: the current page, a screen, the element being edited. Headings, buttons, labels and section captions stay in Inter sentence case.

## Layout

A fixed 232 px sidebar (bg-sidebar, 14 px inset) on the left, the page in the central canvas with 24 px side and 18 px top and bottom margins, and on the Editor a right-hand inspector card. Spacing follows the token scale (2, 4, 8, 12, 16, 24, 32, 48 px): 8 px between items by default, 12 px horizontal button padding, 28 px minimum control height, 16 px inside cards and windows. Labelled rows put the label and optional caption on the left and the control flush right, so every control in a card ends on the same edge. The strip preview is drawn at device proportions: six 100 px slots on a 108 px pitch with an 8 px inset, numbered 01 to 06 beneath.

## Elevation & Depth

Flat by default. Cards, panels and controls sit on tonal steps (canvas, sidebar, surface, raised surface, control) with a 1 px separator edge and no shadow. Only floating layers cast shadows, both from the scrim colour. There are no material effects: tape is a flat fill like everything else, set apart by its hue and its punched capitals, not by relief.

### Shadow Vocabulary
- **Window** (`0 8px 24px` in scrim at half strength): dialogs and floating windows.
- **Popup** (`0 4px 16px` in scrim at 40 %): menus, combo boxes, tooltips.

### Named Rules
**The Flat-Tape Rule.** Tape is flat vinyl: a single fill with 3 px corners, no bevel, edge or highlight, so a name never reads as a button. The neutral tape stays about 1.5:1 apart from the control fill in both themes, so a grey name and a grey button never match. Buttons, cards and chips are flat too; depth is tonal.

## Shapes

Gently rounded throughout: 8 px (md) for buttons, fields, menus, nav rows and notices; 12 px (lg) for cards and windows; 6 px (sm) for segmented options and swatch squares; full rounding for switches and colour dots. Tape is nearly square at 3 px, which is what makes it read as cut vinyl rather than a pill. Empty slots, drop zones and the strip focus ring are dashed 1 px outlines (4 px dash, 3 px gap). Selection and focus are 2 px outlines outside the shape: text-primary for studio controls, strip-text white for strip elements.

## Components

### Buttons
Quiet controls, with one loud one per surface.
- **Shape:** gently rounded (8 px), 28 px tall, 12 px by 5 px padding.
- **Primary:** saffron fill, saffron ink label and icon ("Run tap action", "Create", "Install plugin…", "Export…").
- **Secondary:** bg-control fill, text-primary label; hover steps to bg-control-hover with a separator hairline. Icon buttons use a 16 px Tabler icon in the text colour.
- **Press:** fill tints 8 % toward text-primary and the target shrinks to 97 % on a press spring; with reduce motion only the colour changes.
- **Destructive:** a menu item or button with danger text, never a red fill.

### Segmented Controls
- **Style:** bg-control track, 8 px radius, 2 px inset; options split the width evenly at 24 px tall.
- **State:** selected option is a saffron fill with saffron ink in bold; others text-secondary on transparent; disabled text-tertiary.

### Switches
- **Style:** 34 by 20 px track, 8 px white knob.
- **State:** on is saffron; off is bg-control-hover in dark, a mid grey (about 3:1) in light. The knob slides with egui's responsive animation.

### Cards / Containers
- **Corner Style:** 12 px.
- **Background:** bg-surface with a 1 px separator.
- **Shadow Strategy:** none (see Elevation & Depth).
- **Internal Padding:** 16 px.

### Inputs / Fields
- **Style:** bg-control fill, no stroke, 8 px radius, body text.
- **Focus:** egui's text cursor and accent selection; custom-painted controls get a 2 px text-primary ring 2 px outside when reached by Tab.
- **Checkboxes:** always show a 1 px text-tertiary edge so an unchecked box reads on light surfaces.

### Navigation
- **Style:** 34 px rows in the sidebar, a 16 px icon tinted in the page's tape hue, the label in 13 px Inter.
- **Hover:** bg-control fill, 8 px radius.
- **Current:** the label becomes a 15 px tape in the page's hue; the row takes no extra fill.

### Label Tape (signature)
The studio's identity: a name punched in Barlow Condensed Bold capitals on a short strip of flat tape with 3 px corners. Padding is 60 % of the type size horizontally and 38 % vertically. Each hue has a fixed ink (saffron ink on saffron, neutral ink on neutral, white on the page hues). Long names are cut with an ellipsis to fit their container. Screen-card tapes are numbered like the strip's slots ("01 HOME"), saffron for the screen being edited and shown live, neutral for the others. Tape is exposed to screen readers as a label carrying the original text.

### Colour Choice
Seven named swatch dots (17 px, hairline edged) and a custom colour square on its own line; the chosen one gets a 2 px text-primary ring. These are the person's strip colours, not system colours.

### Notices
Tinted callouts at 8 px radius: warning-bg with warning ink, or the status colour at 12 % with its full colour for success, danger and info, each led by a 16 px icon.

## Do's and Don'ts

### Do:
- **Do** name the current page, each screen and the element being edited on tape, in that page's hue or neutral.
- **Do** put saffron ink (tape-on-saffron) on every saffron fill, in both themes.
- **Do** use saffron for what is on, chosen or runs now: the primary action, on switches, the selected segment, the live screen.
- **Do** keep indigo (accent) for links, text selection, info and drag and drop. Slider fills use the neutral text-secondary ink, so the chrome's only hues are the page tapes and saffron.
- **Do** keep surfaces warm (the canvas, sidebar and controls lean toward yellow-brown) in both themes.
- **Do** draw the strip preview with the strip-* colours only, as the active strip look sets them.

### Don't:
- **Don't** put tape, saffron or any studio colour on the strip preview.
- **Don't** set saffron as text or an outline on light surfaces (about 2:1); darken it 35 % where a saffron mark must sit on the light sidebar.
- **Don't** use tape type for headings, buttons or section captions.
- **Don't** give two pages the same tape hue, or use a page hue for anything but that page.
- **Don't** add shadows or bevels to cards, buttons or tape; depth is tonal.
