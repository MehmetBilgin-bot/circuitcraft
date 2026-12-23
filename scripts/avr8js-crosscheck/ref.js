// Part of scripts/avr8js-crosscheck: runs Intel HEX programs in avr8js (MIT),
// installed by crosscheck.py, as a black box.
const fs = require('fs');
const a = require('avr8js');
function loadHex(text) {
  const mem = new Uint8Array(0x8000).fill(0xff);
  let base = 0;
  for (const line of text.split(/\r?\n/)) {
    if (!line.startsWith(':')) continue;
    const n = parseInt(line.substr(1, 2), 16);
    const addr = parseInt(line.substr(3, 4), 16);
    const type = parseInt(line.substr(7, 2), 16);
    if (type === 4) base = parseInt(line.substr(9, 4), 16) << 16;
    if (type !== 0) continue;
    for (let i = 0; i < n; i++) mem[base + addr + i] = parseInt(line.substr(9 + 2 * i, 2), 16);
  }
  return new Uint16Array(mem.buffer);
}
const [hexPath, cyclesArg, adc0] = process.argv.slice(2);
const cpu = new a.CPU(loadHex(fs.readFileSync(hexPath, 'utf8')));
new a.AVRTimer(cpu, a.timer0Config);
new a.AVRTimer(cpu, a.timer1Config);
new a.AVRTimer(cpu, a.timer2Config);
const clock = new a.AVRClock(cpu, 16e6, a.clockConfig);
new a.AVRWatchdog(cpu, a.watchdogConfig, clock);
new a.AVREEPROM(cpu, new a.EEPROMMemoryBackend(1024));
const adc = new a.AVRADC(cpu, a.adcConfig);
if (adc0 !== undefined) adc.channelValues[0] = parseFloat(adc0);
const usart = new a.AVRUSART(cpu, a.usart0Config, 16e6);
const bytes = [];
usart.onByteTransmit = (v) => bytes.push([cpu.cycles, v]);
const changes = [];
const ports = { B: new a.AVRIOPort(cpu, a.portBConfig), C: new a.AVRIOPort(cpu, a.portCConfig), D: new a.AVRIOPort(cpu, a.portDConfig) };
const last = {};
for (const [name, port] of Object.entries(ports)) {
  port.addListener(() => {
    for (let i = 0; i < 8; i++) {
      const st = port.pinState(i);
      const key = 'P' + name + i;
      if (last[key] !== st) {
        if (last[key] !== undefined || st !== a.PinState.Input) changes.push([cpu.cycles, key, a.PinState[st]]);
        last[key] = st;
      }
    }
  });
}
const end = parseInt(cyclesArg, 10);
while (cpu.cycles < end) {
  a.avrInstruction(cpu);
  cpu.tick();
}
console.log(JSON.stringify({ changes, bytes }));
