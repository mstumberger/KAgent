"""The card "This computer" of Settings -> Security checks (security-checks.md section 19.7), used by test-seccheck-web.py. It runs
while security checks are switched off, so the test daemon never looks at this machine's processes."""
import json

CARD = "[...document.querySelectorAll('.ui-card')].find(c => c.querySelector('h3')?.textContent === 'This computer')"
SWITCH = f"({CARD}).querySelector('input[type=checkbox]')"
NAMES = f"({CARD}).querySelector('textarea')"
SAVE = f"[...({CARD}).querySelectorAll('button')].find(b => b.textContent.trim() === 'Save programs')"


async def type_in(page, text):
    await page.js(f"(() => {{ const e = {NAMES}; Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(e, {json.dumps(text)}); e.dispatchEvent(new Event('input', {{ bubbles: true }})); }})()")


async def run(page, results):
    await page.until(f"!!({CARD})", "the card of this computer")
    results["this computer is not watched until the owner says so, and the card says nothing is stopped or sent"] = await page.js(f"(() => {{ const c = {CARD}; return !({SWITCH}).checked && c.innerText.includes('About every 5 minutes') && c.innerText.includes('no program is stopped') && c.innerText.includes('no request is sent'); }})()")
    await page.js(f"{SWITCH}.click()")
    await page.until(f"{SWITCH}.checked && !{SWITCH}.disabled", "switched on")
    results["switched on while security checks are off: the state says why nothing is looked at"] = await page.js(f"({CARD}).querySelector('[role=status]').innerText.includes('Not looked at: security checks are off')")
    await type_in(page, "not/a/name")
    await page.js(f"{SAVE}.click()")
    await page.until(f"!!({CARD}).querySelector('[role=alert]')", "the refusal")
    results["a program name that is none is refused with a reason"] = await page.js(f"({CARD}).querySelector('[role=alert]').innerText.includes('not a process name')")
    others = "[...document.querySelectorAll('.ui-card')].filter(c => c.querySelector('h3')?.textContent === 'Trusted addresses' && c.querySelector('[role=alert]')).length"
    results["the refusal of a program name stands on its own card only"] = await page.js(f"{others} === 0")
    await type_in(page, "mitmproxy\ncharles")
    await page.js(f"{SAVE}.click()")
    await page.until(f"(() => {{ const c = {CARD}; return !!c && !c.querySelector('[role=alert]') && ({SAVE}).disabled; }})()", "saved")
    await page.send("Page.reload")
    await page.until(f"!!({CARD})", "the card again")
    results["the switch and the trusted programs are kept"] = await page.js(f"({SWITCH}).checked && ({NAMES}).value === 'mitmproxy\\ncharles'")
    await page.js(f"{SWITCH}.click()")
    await page.until(f"!{SWITCH}.checked && !{SWITCH}.disabled", "switched off again")
    results["switched off: no state line"] = await page.js(f"!({CARD}).querySelector('[role=status]')")
