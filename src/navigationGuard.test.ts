import { afterEach, describe, expect, it } from "vitest";
import { installNavigationGuard } from "./navigationGuard";

describe("installNavigationGuard", () => {
  let remove: (() => void) | null = null;
  afterEach(() => {
    remove?.();
    document.body.innerHTML = "";
  });

  function click(el: Element, type = "click") {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true });
    el.dispatchEvent(event);
    return event.defaultPrevented;
  }

  it("bloque un lien vers une autre origine, même par un élément enfant", () => {
    remove = installNavigationGuard();
    document.body.innerHTML = '<a href="https://evil.fr/"><span>ici</span></a>';
    expect(click(document.querySelector("span")!)).toBe(true);
    expect(click(document.querySelector("a")!, "auxclick")).toBe(true);
  });

  it("laisse passer les clics ordinaires", () => {
    remove = installNavigationGuard();
    document.body.innerHTML = '<button>ok</button><a href="#ancre">ancre</a>';
    expect(click(document.querySelector("button")!)).toBe(false);
    expect(click(document.querySelector("a")!)).toBe(false);
  });
});
