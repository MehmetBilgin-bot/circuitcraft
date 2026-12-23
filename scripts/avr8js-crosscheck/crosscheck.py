#!/usr/bin/env python3
"""Cross-checks the ATmega328P model against avr8js (MIT licence), run as a
black box: the same programs run in both, and the pin change intervals
and serial bytes are printed side by side.

Usage (from the repository root, after `cargo build -p circuitcraft-cli`):

    python3 scripts/avr8js-crosscheck/crosscheck.py

avr8js 0.21.1 is installed with npm into a temporary directory. Known
difference: in fast PWM avr8js keeps the output high for OCR timer clocks;
the datasheet's waveform (a one-clock spike at OCR = 0) gives OCR + 1,
which is what CircuitCraft does.
"""
import json, os, subprocess, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CLI = os.path.join(ROOT, 'target', 'debug', 'circuitcraft-cli')
WORK = os.path.join(tempfile.gettempdir(), 'cc-avr8js')
REF = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'ref.js')
os.makedirs(os.path.join(WORK, 'cases'), exist_ok=True)
if not os.path.isdir(os.path.join(WORK, 'node_modules', 'avr8js')):
    subprocess.run(['npm', 'install', '--prefix', WORK, 'avr8js@0.21.1'], check=True)
V=".org 0\n    rjmp main\n"
cases = {
 'timer0_ovf_isr': (V+".org OVF0addr\n    sbi PINB, PINB5\n    reti\n.org 0x34\nmain:\n    sbi DDRB, DDB5\n    ldi r16, (1<<WGM01)|(1<<WGM00)\n    out TCCR0A, r16\n    ldi r16, (1<<CS01)|(1<<CS00)\n    out TCCR0B, r16\n    ldi r16, 1<<TOIE0\n    sts TIMSK0, r16\n    sei\nloop:\n    rjmp loop\n", 200000, None),
 'timer1_ctc_toggle': (V+".org 0x34\nmain:\n    sbi DDRB, DDB1\n    ldi r16, high(999)\n    sts OCR1AH, r16\n    ldi r16, low(999)\n    sts OCR1AL, r16\n    ldi r16, 1<<COM1A0\n    sts TCCR1A, r16\n    ldi r16, (1<<WGM12)|(1<<CS11)\n    sts TCCR1B, r16\nloop:\n    rjmp loop\n", 100000, None),
 'timer0_fast_pwm': (V+".org 0x34\nmain:\n    sbi DDRD, DDD6\n    ldi r16, 63\n    out OCR0A, r16\n    ldi r16, (1<<COM0A1)|(1<<WGM01)|(1<<WGM00)\n    out TCCR0A, r16\n    ldi r16, 1<<CS01\n    out TCCR0B, r16\nloop:\n    rjmp loop\n", 30000, None),
 'timer1_phase_correct': (V+".org 0x34\nmain:\n    sbi DDRB, DDB2\n    ldi r16, 0\n    sts OCR1BH, r16\n    ldi r16, 64\n    sts OCR1BL, r16\n    ldi r16, (1<<COM1B1)|(1<<WGM10)\n    sts TCCR1A, r16\n    ldi r16, 1<<CS10\n    sts TCCR1B, r16\nloop:\n    rjmp loop\n", 6000, None),
 'timer2_ctc_isr': (V+".org OC2Aaddr\n    sbi PINB, PINB0\n    reti\n.org 0x34\nmain:\n    sbi DDRB, DDB0\n    ldi r16, 249\n    sts OCR2A, r16\n    ldi r16, 1<<WGM21\n    sts TCCR2A, r16\n    ldi r16, (1<<CS21)|(1<<CS20)\n    sts TCCR2B, r16\n    ldi r16, 1<<OCIE2A\n    sts TIMSK2, r16\n    sei\nloop:\n    rjmp loop\n", 100000, None),
 'timer2_phase_pwm': (V+".org 0x34\nmain:\n    sbi DDRB, DDB3\n    ldi r16, 100\n    sts OCR2A, r16\n    ldi r16, (1<<COM2A1)|(1<<WGM20)\n    sts TCCR2A, r16\n    ldi r16, 1<<CS21\n    sts TCCR2B, r16\nloop:\n    rjmp loop\n", 40000, None),
 'timer1_fast_icr_top': (V+".org 0x34\nmain:\n    sbi DDRB, DDB1\n    ldi r16, high(399)\n    sts ICR1H, r16\n    ldi r16, low(399)\n    sts ICR1L, r16\n    ldi r16, high(99)\n    sts OCR1AH, r16\n    ldi r16, low(99)\n    sts OCR1AL, r16\n    ldi r16, (1<<COM1A1)|(1<<WGM11)\n    sts TCCR1A, r16\n    ldi r16, (1<<WGM13)|(1<<WGM12)|(1<<CS10)\n    sts TCCR1B, r16\nloop:\n    rjmp loop\n", 5000, None),
 'usart_hi': (V+".org 0x34\nmain:\n    ldi r16, 103\n    sts UBRR0L, r16\n    ldi r16, 1<<TXEN0\n    sts UCSR0B, r16\n    ldi ZL, lo8(text*2)\n    ldi ZH, hi8(text*2)\nnext:\n    lpm r17, Z+\n    tst r17\n    breq done\nwait:\n    lds r16, UCSR0A\n    sbrs r16, UDRE0\n    rjmp wait\n    sts UDR0, r17\n    rjmp next\ndone:\n    rjmp done\ntext:\n    .db \"Hello\", 0\n", 120000, None),
}
eng = open(os.path.join(ROOT, 'crates', 'engine', 'src', 'commands', 'mcu.rs')).read()
def const(name):
    i = eng.index('pub const %s: &str =' % name)
    i = eng.index('"', i) + 1
    j = eng.index('";\n', i)
    return eng[i:j].replace('\\"','"')
cases['timer_blink'] = (const('TIMER_BLINK_ASM'), 26_000_000, None)
cases['adc_serial'] = (const('ADC_SERIAL_ASM'), 2_000_000, 2.5)
def ours(src, n, adc):
    params = {"source": src, "max_cycles": n, "until_break": False}
    if adc is not None:
        params["inputs"] = [{"pin": "PC0", "at_us": 0, "volts": adc}]
    script = [{"command": "mcu.assemble", "params": {"source": src}}, {"command": "mcu.run", "params": params}]
    script_path = os.path.join(WORK, 's.json')
    open(script_path, 'w').write(json.dumps(script))
    out = subprocess.run([CLI, 'run', script_path], capture_output=True, text=True)
    r = json.loads(out.stdout)['results']
    return r[0]['hex'], r[1]
def intervals(ch, pin):
    t = [c[0] for c in ch if c[1] == pin]
    return [b - a for a, b in zip(t, t[1:])]
for name, (src, n, adc) in cases.items():
    hexs, run = ours(src, n, adc)
    hex_path = os.path.join(WORK, 'cases', name + '.hex')
    open(hex_path, 'w').write(hexs)
    args = ['node', REF, hex_path, str(n)] + ([str(adc)] if adc is not None else [])
    env = dict(os.environ, NODE_PATH=os.path.join(WORK, 'node_modules'))
    ref = json.loads(subprocess.run(args, capture_output=True, text=True, env=env).stdout)
    my = [(c['cycle'], c['pin'], c['drive']) for c in run['changes']]
    pins = sorted(set(c[1] for c in my) | set(c[1] for c in ref['changes']))
    print('==', name)
    for p in pins:
        a = intervals(my, p); b = intervals(ref['changes'], p)
        first_my = [c[0] for c in my if c[1]==p][:3]; first_ref = [c[0] for c in ref['changes'] if c[1]==p][:3]
        same = a[2:12] == b[2:12]
        print('  %s ours %d changes, ref %d; first ours %s ref %s; intervals ours %s ref %s %s' % (p, len(a)+1, len(b)+1, first_my, first_ref, a[1:7], b[1:7], 'SAME' if same else 'DIFF'))
    if ref['bytes'] or run.get('serial'):
        rb = ref['bytes']
        print('  serial ours %r ref %r' % (run.get('serial'), ''.join(chr(v) for _, v in rb)))
        print('  ref byte cycles', [c for c, _ in rb][:6], 'diffs', [b[0]-a[0] for a,b in zip(rb, rb[1:])][:5])
