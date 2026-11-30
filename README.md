# Beebo

A tiny voxel bee that lives on your Windows desktop. She roams, naps, tends a little garden and reacts to what you're doing.

## What she does

### Her menu

Click her and she stops to listen. Tell her to stay put, go lie down, get back to roaming, or just give her a pet.

![Bee menu](docs/menu.jpg)

### Pets

Pick **Pet** and she does a happy little loop with hearts floating up. She's very easy to please.

![Petting](docs/pet.gif)

### Flowers

Pull a flower out of the garden and she'll come eat right out of your hand. She also gathers pollen on her own while roaming: her fuzzy coat gets speckled with it, and she carries it to another flower or a bare patch of grass, where a new seedling sprouts. Your garden grows over time and is saved between sessions.

![Bringing her a flower](docs/flowers.gif)

### Don't drag her around

You can drag her anywhere and even toss her. Swing her too hard, though, and she gets angry and sulks for a while: she turns her nose up at you and flies away from your cursor until she's forgiven you.

![Dragging her makes her angry](docs/drag.gif)

### Lying down

Tell her to **Go Lay Down** and she settles on the grass and dozes off until you drag her out of bed or pick something else.

![Lying down](docs/lay-down.gif)

### Reading

When she's not flying around she likes to sit on the grass with her glasses and a good book.

![Reading](docs/reading.jpg)

### Naps

She takes naps on her own, and dozes off when you step away from the computer for a couple of minutes. When you're back she wakes up happy to see you.

![Sleeping](docs/sleeping.jpg)

### And she notices things

- Playing a video? She sits down and watches with you.
- Music on? She dances.
- Launched a game? She gets excited and sits down to watch.
- An app flashing in the taskbar (a new message, say)? She flies over to your cursor to let you know.
- Sometimes she lands on top of the window you're working in and wanders along it.
- She and her garden hide when something goes fullscreen.

## About

Native Rust (Win32 + Direct3D 11 + DirectComposition). A single exe with no runtime.

## Install

Download `beebo.exe` from the [latest release](../../releases/latest) and run it. Quit from the tray icon.

To update, right-click the tray icon and pick **Check for updates**.

The exe isn't code-signed yet, so Windows SmartScreen may warn on first launch: click **More info → Run anyway**.

Garden state is saved to `%APPDATA%\beebo\`.

## Build

```sh
cd native
cargo build --release
# -> native/target/release/beebo.exe
```

Requires Windows 10/11 and a recent stable Rust toolchain (edition 2024).

## Credits

- Bee model: ["Minecraft Bee"](https://sketchfab.com/3d-models/minecraft-bee-ea8a17335c21471082af7c362873b969) by [trmhtk2](https://sketchfab.com/trmhtk2), licensed [CC BY 4.0](http://creativecommons.org/licenses/by/4.0/).

Not affiliated with or endorsed by Mojang or Microsoft. Minecraft is a trademark of Mojang Synergies AB.

## License

Code is MIT, see [LICENSE](LICENSE). The bee model keeps its own CC BY 4.0 license.
