globalThis.grayPage ??= (() => {
  const refs = new Map(), known = new WeakMap(), secrets = new WeakSet(), closed = new WeakMap();
  let next = 1, bar = null, barSays = null;

  const PASSWORD = /pass ?(word|code|phrase)|passwd|pwd|kata ?sandi|contraseñ|mot de passe|passwort|senha|\bpin\b(?! ?code)/i;
  const CODE = /\b(otp|2fa|mfa|totp)\b|one.?time|(verification|verify|security|authenticat\w*|auth|login|sign.?in|confirmation|sms|access) ?(code|pin)|(code|digit)s? (we|you|sent|from)|kode (otp|verifikasi|keamanan)/i;
  const CARD = /\b(cvv|cvc|csc|iban)\b|(card|kartu|kredit) ?(number|no\b|num|holder|expir|code)|name on card|nomor kartu|credit ?card|expir(y|ation)|routing ?(number|no)|(bank|account) ?number|nomor rekening|sort code/i;
  const PAY = /\bpay\b|\bbuy\b|purchase|(place|submit|complete|confirm)( your| my| the)? (order|booking|payment)|order now|check ?out now|complete checkout|subscribe|start (my |your )?(free )?trial|donate|\btip\b|transfer|send money|withdraw|deposit|upgrade (now|plan|to)|\bbayar\b|\bbeli\b|pesan sekarang|langganan|kirim uang/i;
  const SIGN = /\b(sign|log) ?(in|on|up)\b|create (an )?account|\bregister\b|(continue|sign|log|lanjut\w*).{0,8} (with|dengan) (google|apple|facebook|microsoft|github|x|twitter)|\bauthori[sz]e\b|grant access|\bmasuk\b|\bdaftar\b/i;
  const SEND = /\b(send|post|publish|share|reply|comment|tweet|delete|remove|discard|erase|unsubscribe|cancel \w+|deactivate|close account|submit|confirm|approve|accept|agree|invite|follow|save changes|apply|book|reserve|kirim|hapus|balas|bagikan|setuju|batalkan|konfirmasi)\b/i;
  const CHECKS = /\/recaptcha\/|hcaptcha\.com|challenges\.cloudflare\.com|arkoselabs\.com|funcaptcha|geetest|captcha-delivery\.com|\/captcha/i;
  const FRAMES_PAY = /stripe\.com|braintree|adyen|paypal|checkout\.com|squareup|midtrans|xendit/i;

  const line = (said, most = 120) => {
    said = String(said ?? "").replace(/[\u00ad\u034f\u061c\u180e\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff\u{e0000}-\u{e007f}]/gu, "")
      .replace(/\s+/g, " ").trim();
    return said.length > most ? `${said.slice(0, most - 1)}…` : said;
  };
  const rootOf = (e) => e.shadowRoot ?? closed.get(e);
  const split = (said) => String(said ?? "").replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ");

  function* every(node = document.documentElement) {
    for (const e of node.children ?? []) {
      if (e === bar) continue;
      yield e;
      const root = rootOf(e);
      if (root) yield* every(root);
      yield* every(e);
    }
  }

  function seen(e) {
    if (!e.checkVisibility({opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true})) return false;
    const box = e.getBoundingClientRect();
    if (getComputedStyle(e).display === "contents") return true;
    return box.width > 1 && box.height > 1 && box.right + scrollX > 0 && box.bottom + scrollY > 0;
  }

  function nameOf(e) {
    const by = (e.getAttribute("aria-labelledby") ?? "").split(/\s+/).map((id) => id && e.getRootNode().getElementById?.(id)?.textContent);
    const button = /^(submit|button|reset)$/.test(e.type) && e.tagName === "INPUT";
    const field = /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName);
    return line([by.filter(Boolean).join(" "), e.getAttribute("aria-label"), button && (e.value || e.type),
      [...(e.labels ?? [])].map((l) => l.innerText).join(" "), !field && !e.isContentEditable && e.innerText, e.placeholder,
      e.querySelector?.("img[alt]")?.alt, e.querySelector?.("svg title")?.textContent, e.title, e.alt, e.name].find((s) => s && line(s)), 80);
  }

  function secret(e) {
    if (!/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName) || /^(hidden|submit|button|reset|image|checkbox|radio|search)$/.test(e.type)) return null;
    if (e.type === "password") secrets.add(e);
    const auto = (e.autocomplete ?? "").toLowerCase();
    if (/\bcc-/.test(auto)) return "payment";
    if (secrets.has(e) || /current-password|new-password|one-time-code/.test(auto)) return "sign-in";
    const about = [e.name, e.id, e.placeholder, e.getAttribute("aria-label"), nameOf(e)].map(split).join(" | ");
    if (CARD.test(about)) return "payment";
    return PASSWORD.test(about) || CODE.test(about) ? "sign-in" : null;
  }

  function checking() {
    const solved = [...document.querySelectorAll("[name=g-recaptcha-response],[name=h-captcha-response],[name=cf-turnstile-response]")];
    if (solved.length && solved.every((e) => e.value)) return false;
    if (/^(just a moment|attention required|verify(ing)? (that )?you are (a )?human|are you a (robot|human))/i.test(document.title.trim())) return true;
    for (const e of every()) {
      const src = e.tagName === "IFRAME" ? e.src : "";
      if (src && CHECKS.test(src) && !/size=invisible/.test(src) && seen(e)) return true;
      if (/^(H1|H2|H3|LABEL|BUTTON)$/.test(e.tagName) && e.textContent.length < 120 &&
        /(verify|confirm|prove|check).{0,20} (you|you're|you are).{0,12}(human|person|robot)|i('|’)?m not a robot|i am (not a robot|human)|bukan robot/i.test(e.textContent) && seen(e)) return true;
    }
    return false;
  }

  const walled = () => checking() && line(document.body?.innerText ?? "", 2000).length < 700;

  function need(within = null) {
    if (checking()) return "check";
    let found = null;
    for (const e of within ? within.elements ?? within.querySelectorAll("*") : every()) {
      if (e.tagName === "IFRAME" && FRAMES_PAY.test(e.src) && seen(e)) return "payment";
      const kind = secret(e);
      if (kind && seen(e)) {
        if (kind === "payment") return kind;
        found = kind;
      }
    }
    return found;
  }

  function ref(e) {
    if (!known.has(e)) {
      known.set(e, next);
      refs.set(next++, new WeakRef(e));
    }
    return known.get(e);
  }

  const ROLES = /^(button|link|tab|menuitem\w*|option|checkbox|radio|switch|combobox|treeitem)$/;
  function kindOf(e) {
    const role = e.getAttribute("role") ?? "";
    if (e.tagName === "A" && e.href) return "link";
    if (e.tagName === "BUTTON" || e.tagName === "SUMMARY") return ROLES.test(role) ? role : "button";
    if (e.tagName === "SELECT") return "list";
    if (e.tagName === "TEXTAREA") return "field";
    if (e.tagName === "INPUT") {
      if (e.type === "hidden") return null;
      if (/^(submit|button|reset|image)$/.test(e.type)) return "button";
      return /^(checkbox|radio|file)$/.test(e.type) ? e.type : "field";
    }
    if (e.isContentEditable && !e.parentElement?.isContentEditable) return "field";
    if (ROLES.test(role)) return role;
    if (e.hasAttribute("onclick")) return "button";
    const hand = (x) => x && getComputedStyle(x).cursor === "pointer";
    return hand(e) && !hand(e.parentElement) && !e.closest("a,button,label") && !e.querySelector("a,button,input,select,textarea") ? "button" : null;
  }

  function describe(e, kind) {
    const name = nameOf(e), n = ref(e);
    const private_ = secret(e);
    if (private_) return `[${kind} "${name}", for the person only]`;
    if (kind === "file") return `[file "${name}", for the person only]`;
    const off = e.disabled || e.getAttribute("aria-disabled") === "true" ? " (off)" : "";
    if (kind === "link") {
      const to = new URL(e.href, location.href);
      return `[${n} link "${name}"${to.host !== location.host && to.host ? ` to ${to.host}` : ""}]`;
    }
    if (kind === "list") {
      const all = [...e.options].map((o) => line(o.text, 40));
      return `[${n} list "${name}" = "${line(e.selectedOptions[0]?.text, 40)}", of: ${all.slice(0, 30).join(" | ")}${all.length > 30 ? " | …" : ""}]${off}`;
    }
    if (kind === "field") return `[${n} field "${name}" = "${line(e.value ?? e.innerText, 200)}"]${off}`;
    if (/checkbox|radio|switch/.test(kind)) {
      const on = e.checked ?? e.getAttribute("aria-checked") === "true";
      return `[${n} ${kind} "${name}" ${on ? "on" : "off"}]${off}`;
    }
    const open = e.getAttribute("aria-expanded") ?? e.getAttribute("aria-selected");
    return `[${n} ${kind} "${name}"${open === "true" ? " open" : ""}]${off}`;
  }

  function outline() {
    const rows = [];
    let row = "";
    const end = (lead = "") => {
      const said = line(row, 1500);
      if (said) rows.push(lead + said);
      row = "";
    };
    const walk = (node) => {
      if (node.nodeType === Node.TEXT_NODE) {
        row += node.data;
        return;
      }
      if (node.nodeType !== Node.ELEMENT_NODE || node === bar) return;
      const tag = node.tagName.toUpperCase();
      if (/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|HEAD|SVG|CANVAS|VIDEO|AUDIO|OBJECT)$/.test(tag)) return;
      const style = getComputedStyle(node);
      const childless = !node.children.length && !rootOf(node);
      if (style.display === "none" || (childless && !seen(node)) || parseFloat(style.opacity) < 0.05 || parseFloat(style.fontSize) < 4) return;
      const block = !/^(inline|contents)/.test(style.display) || tag === "BR";
      if (tag === "IFRAME") {
        if (!seen(node)) return;
        end();
        let from = "";
        try { from = new URL(node.src).host; } catch {}
        rows.push(`[a page inside the page${from && ` from ${from}`}, not read]`);
        return;
      }
      if (tag === "IMG") {
        if (node.alt) row += ` [picture "${line(node.alt, 80)}"] `;
        return;
      }
      const kind = kindOf(node);
      if (kind) {
        if (!seen(node) && !/checkbox|radio|file/.test(node.type ?? "")) return;
        if (block && !/inline/.test(style.display)) end();
        row += ` ${describe(node, kind)} `;
        if (block && !/inline/.test(style.display)) end();
        return;
      }
      if (block) end();
      const root = rootOf(node);
      for (const child of root ? root.childNodes : tag === "SLOT" && node.assignedNodes().length ? node.assignedNodes() : node.childNodes) walk(child);
      if (style.visibility === "hidden") row = "";
      if (block) end(/^H[1-6]$/.test(tag) ? "# " : tag === "LI" ? "- " : "");
      else if (tag === "TD" || tag === "TH") row += " | ";
    };
    if (document.body) walk(document.body);
    end();
    return rows;
  }

  function find(n) {
    const e = refs.get(Number(n))?.deref();
    return e?.isConnected ? e : null;
  }

  function guard(e, label, sure) {
    if (checking()) return {person: "check"};
    if (secret(e)) return {person: secret(e)};
    if (e.type === "file") return {person: "file"};
    const link = e.closest("a[href]:not([href^='#']):not([href^='javascript:']):not([role=button])");
    if (PAY.test(label) && !link) return {person: "payment"};
    const form = e.form ?? e.closest("form");
    const sends = e.type === "submit" || e.type === "image" || (e.tagName === "BUTTON" && e.type !== "button" && form);
    if (sends && form) {
      const kind = need(form);
      if (kind) return {person: kind};
    }
    if (SIGN.test(label) && !link) return {person: "sign-in"};
    const posts = sends && form?.method === "post";
    if (!sends && /continue|next|submit|verify|confirm|lanjut/i.test(label)) {
      const kind = need();
      if (kind) return {person: kind};
    }
    if ((posts || (!link && SEND.test(label)) || (link && (PAY.test(label) || /delete|remove|cancel \w+|unsubscribe|hapus/i.test(label)))) && !agreed(sure, label, form)) {
      return {confirm: label || "this button", text: filled(form)};
    }
    return null;
  }

  const agreed = (sure, label, form) => sure && sure.label === (label || "this button") && sure.text === filled(form);

  function filled(form) {
    const scope = form ?? document;
    return line([...scope.querySelectorAll("input,textarea,select,[contenteditable]")]
      .filter((e) => !secret(e) && !/^(hidden|submit|button|reset|image|file|checkbox|radio)$/.test(e.type) && seen(e))
      .map((e) => (e.tagName === "SELECT" ? e.selectedOptions[0]?.text : e.value ?? e.innerText)).filter((s) => line(s)).join(" / "), 400);
  }

  function press(e) {
    e.scrollIntoView({block: "center"});
    const box = e.getBoundingClientRect();
    const at = {bubbles: true, cancelable: true, composed: true, view: window,
      clientX: box.left + box.width / 2, clientY: box.top + box.height / 2, button: 0};
    for (const name of ["pointerover", "pointerdown", "mousedown"]) {
      e.dispatchEvent(new (name.startsWith("pointer") ? PointerEvent : MouseEvent)(name, {...at, pointerId: 1, isPrimary: true}));
    }
    e.focus?.({preventScroll: true});
    for (const name of ["pointerup", "mouseup"]) {
      e.dispatchEvent(new (name.startsWith("pointer") ? PointerEvent : MouseEvent)(name, {...at, pointerId: 1, isPrimary: true}));
    }
    e.click();
  }

  function fill(e, text) {
    e.focus();
    if (e.isContentEditable) {
      getSelection().selectAllChildren(e);
      document.execCommand("insertText", false, text);
      return;
    }
    const proto = e.tagName === "TEXTAREA" ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(proto.prototype, "value").set.call(e, text);
    e.dispatchEvent(new InputEvent("input", {bubbles: true, composed: true, data: text, inputType: "insertText"}));
    e.dispatchEvent(new Event("change", {bubbles: true}));
  }

  const lost = (n) => ({error: `There is no [${n}] on the page any more. Look again.`});

  const VERBS = {
    look({find: words, from = 0}) {
      if (walled()) return {blocked: true};
      let rows = outline();
      if (words) rows = rows.filter((r) => r.toLowerCase().includes(String(words).toLowerCase()));
      const lines = [];
      let size = 0, n = Math.max(0, Number(from) || 0);
      for (; n < rows.length && size < 9000; n++) {
        lines.push(rows[n]);
        size += rows[n].length + 3;
      }
      return {title: line(document.title), url: line(location.href, 300), lines, more: n < rows.length ? n : null, need: need()};
    },
    need: () => ({need: need()}),
    click({ref: n, sure, text_sure}) {
      const e = find(n);
      if (!e) return lost(n);
      if (!seen(e) && !/checkbox|radio/.test(e.type)) return {error: `[${n}] can't be seen now.`};
      const label = nameOf(e);
      const no = guard(e, label, sure && {label: sure, text: text_sure});
      if (no) return no;
      const link = e.closest("a[href]");
      if (link && /^https?:/.test(link.href) && link.href.split("#")[0] !== location.href.split("#")[0] &&
        (link.target === "_blank" || link.origin !== location.origin)) return {go: link.href};
      press(e);
      return {};
    },
    type({ref: n, text, enter, sure, text_sure}) {
      const e = find(n);
      if (!e) return lost(n);
      if (checking()) return {person: "check"};
      if (secret(e)) return {person: secret(e)};
      if (!/^(INPUT|TEXTAREA)$/.test(e.tagName) && !e.isContentEditable) return {error: `[${n}] is not a field.`};
      if (!sure) fill(e, String(text ?? ""));
      if (!enter) return {};
      const button = e.form && [...e.form.elements].find((b) => b.type === "submit" || b.type === "image");
      if (button && e.tagName === "INPUT") {
        const no = guard(button, nameOf(button), sure && {label: sure, text: text_sure});
        if (no) return no;
        press(button);
        return {};
      }
      const kind = need(e.form);
      if (kind) return {person: kind};
      const label = `Enter in ${nameOf(e) || "this field"}`;
      if ((e.tagName !== "INPUT" || e.form?.method === "post") && !agreed(sure && {label: sure, text: text_sure}, label, e.form)) return {confirm: label, text: filled(e.form)};
      const key = {key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true, composed: true};
      const go = e.dispatchEvent(new KeyboardEvent("keydown", key)) && e.dispatchEvent(new KeyboardEvent("keypress", key));
      e.dispatchEvent(new KeyboardEvent("keyup", key));
      if (go && e.form && e.tagName === "INPUT") e.form.requestSubmit();
      return {};
    },
    pick({ref: n, option}) {
      const e = find(n);
      if (!e) return lost(n);
      if (checking()) return {person: "check"};
      if (secret(e)) return {person: secret(e)};
      if (e.tagName !== "SELECT") return {error: `[${n}] is not a list. Click it instead.`};
      const want = line(option).toLowerCase();
      const all = [...e.options];
      const o = all.find((x) => line(x.text).toLowerCase() === want) ?? all.find((x) => line(x.text).toLowerCase().includes(want));
      if (!o) return {error: `There is no "${line(option)}" in that list.`};
      e.value = o.value;
      o.selected = true;
      e.dispatchEvent(new Event("input", {bubbles: true}));
      e.dispatchEvent(new Event("change", {bubbles: true}));
      return {};
    },
    scroll({ref: n}) {
      const e = n ? find(n) : null;
      if (n && !e) return lost(n);
      if (e) e.scrollIntoView({block: "center"});
      else scrollTo(0, document.documentElement.scrollHeight);
      return {};
    },
    closed(root) {
      if (root.host !== bar) closed.set(root.host, root);
      return {};
    },
    bar({show, turn}) {
      const now = show ? turn ?? "" : null;
      if (bar?.isConnected && barSays === now) return {};
      bar?.remove();
      bar = null;
      barSays = now;
      if (!show) return {};
      bar = document.createElement("div");
      bar.style.cssText = "all:initial;position:fixed;z-index:2147483647;bottom:16px;left:50%;transform:translateX(-50%)";
      const root = bar.attachShadow({mode: "closed"});
      const row = document.createElement("div");
      row.style.cssText = "display:flex;gap:10px;align-items:center;max-width:90vw;font:13px/1.4 system-ui,sans-serif;color:#f3f1ee;background:#1c1b1a;border:1px solid #57534e;border-radius:10px;padding:8px 8px 8px 14px;box-shadow:0 4px 20px #0004";
      const button = (label, said, main) => {
        const b = document.createElement("button");
        b.textContent = label;
        b.style.cssText = `font:inherit;white-space:nowrap;border-radius:6px;padding:4px 10px;cursor:pointer;${main ? "color:#1c1b1a;background:#fb923c;border:1px solid #fb923c" : "color:#f3f1ee;background:transparent;border:1px solid #57534e"}`;
        b.onclick = (e) => e.isTrusted && globalThis.graySay(said);
        return b;
      };
      const words = document.createElement("span");
      words.textContent = turn ? `Your turn. ${turn}` : "Gray is working here";
      row.append(words);
      if (turn) row.append(button("Carry on", "go", true));
      row.append(button("Stop", "stop", !turn));
      root.append(row);
      document.documentElement.append(bar);
      return {};
    },
  };

  const siteHere = () => `${location.protocol}//${location.hostname.replace(/^www\./, "").replace(/\.$/, "")}`;
  return (verb, args, sites) => {
    if (sites && !sites.includes(siteHere())) return {moved: true};
    return VERBS[verb](args ?? {}) ?? {};
  };
})();
