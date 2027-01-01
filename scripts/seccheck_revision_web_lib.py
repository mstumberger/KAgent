"""A change made elsewhere between the look and the save (security-checks.md section 4, the revision), used by test-seccheck-web.py: the page
says so, shows the lists as they are now and overwrites nothing. Runs while security checks are switched off."""
import json

# The page reads the lists again on every change, so the other window writes at the last moment: when the page's own request goes out.
BEFORE = """(() => {
  const real = window.fetch;
  window.fetch = async (url, init) => {
    if (init?.method === %s && String(url).endsWith(%s)) {
      window.fetch = real;
      window.__sent = JSON.parse(init.body);
      const other = await real(%s, { method: 'PUT', headers: init.headers, body: JSON.stringify({ seccheck: %s }) });
      window.__other = other.status;
    }
    return real(url, init);
  };
})()"""
SAYS = "changed somewhere else in the meantime, so nothing was saved"


def other_window(base, method, path, section):
    return BEFORE % (json.dumps(method), json.dumps(path), json.dumps(f"{base}/api/settings"), json.dumps(section))


async def lists(page, results, press, type_in, trusted, base):
    """`trusted` is the card, which holds 198.51.100.7 and 203.0.113.0/24."""
    box = f"({trusted}).querySelector('textarea')"
    await page.js(other_window(base, "PUT", "/api/settings", {"signs": {"trusted": ["198.51.100.7"]}}))
    await type_in(page, box, "198.51.100.7\n203.0.113.0/24\n192.0.2.1")
    await press(page, trusted, "Save addresses")
    await page.until(f"{box}.value === '198.51.100.7' && !!({trusted}).querySelector('[role=alert]')", "the list as it is now, with the reason")
    results["a list changed elsewhere: the save names the revision of the page and is refused in plain words"] = await page.js(f"window.__other === 200 && /^[0-9a-f]{{64}}$/.test(window.__sent.seccheck.revision) && ({trusted}).querySelector('[role=alert]').innerText.includes({json.dumps(SAYS)})")
    await type_in(page, box, "198.51.100.7\n203.0.113.0/24")
    await press(page, trusted, "Save addresses")
    await page.until(f"(() => {{ const t = ({trusted}); return !t.querySelector('[role=alert]') && t.querySelector('button').disabled && {box}.value.includes('203.0.113.0/24'); }})()", "saved after the new look")
    results["after the new look the same change is saved and the reason goes"] = True


async def confirm(page, results, press, card, base):
    """`card` asks for the confirm. The other window changes a list first."""
    await page.js(other_window(base, "POST", "/api/seccheck/settings/confirm", {"signs": {"trusted": ["192.0.2.9"]}}))
    await press(page, card, "Confirm")
    await page.until(f"!!({card})?.querySelector('[role=alert] ~ [role=alert]') && !({card}).querySelector('button').disabled", "the refused confirm")
    results["a list changed before Confirm: nothing is confirmed and the page says why"] = await page.js(f"window.__other === 200 && /^[0-9a-f]{{64}}$/.test(window.__sent.revision) && ({card}).innerText.includes({json.dumps(SAYS)})")
