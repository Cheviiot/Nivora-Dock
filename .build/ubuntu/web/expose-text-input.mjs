// Patch the IronRDP web component for the Nivora Ubuntu frontend:
// 1. The container disables the RDP clipboard before the ready event.
// 2. Expose Unicode text typing and special keys for the on-screen keyboard.
import {readFileSync, writeFileSync} from 'node:fs';
const path = process.argv[2];
let source = readFileSync(path, 'utf8');

function replaceOnce(needle, replacement, label) {
  if (source.split(needle).length !== 2) {
    throw new Error(`Unexpected IronRDP bundle: ${label}`);
  }
  source = source.replace(needle, replacement);
}

replaceOnce('await a.initClipboard();', 'await Promise.resolve();', 'clipboard bootstrap');

replaceOnce(
  '  setCursorStyleCallback(e, i, r, n) {',
  `  sendText(e) {
    for (const i of Array.from(String(e))) {
      if (i === "\\n") {
        this.doTransactionFromDeviceEvents([
          this.module.DeviceEvent.keyPressed(28),
          this.module.DeviceEvent.keyReleased(28)
        ]);
      } else {
        this.doTransactionFromDeviceEvents([
          this.module.DeviceEvent.unicodePressed(i),
          this.module.DeviceEvent.unicodeReleased(i)
        ]);
      }
    }
  }
  sendKey(e) {
    const i = {
      Backspace: 0x000E, Tab: 0x000F, Enter: 0x001C, Escape: 0x0001,
      Delete: 0xE053, ArrowLeft: 0xE04B, ArrowRight: 0xE04D,
      ArrowUp: 0xE048, ArrowDown: 0xE050, Home: 0xE047, End: 0xE04F
    }[e];
    if (i === void 0) return;
    this.doTransactionFromDeviceEvents([
      this.module.DeviceEvent.keyPressed(i),
      this.module.DeviceEvent.keyReleased(i)
    ]);
  }
  setCursorStyleCallback(e, i, r, n) {`,
  'text input methods',
);

replaceOnce(
  '  getExposedFunctions() {\n    return {\n      setVisibility: this.setVisibility.bind(this),',
  `  sendText(e) {
    this.remoteDesktopService.sendText(e);
  }
  sendKey(e) {
    this.remoteDesktopService.sendKey(e);
  }
  getExposedFunctions() {
    return {
      setVisibility: this.setVisibility.bind(this),`,
  'UserInteraction text methods',
);

replaceOnce(
  '      metaKey: this.metaKey.bind(this),',
  `      metaKey: this.metaKey.bind(this),
      sendText: this.sendText.bind(this),
      sendKey: this.sendKey.bind(this),`,
  'exposed text methods',
);

writeFileSync(path, source);
