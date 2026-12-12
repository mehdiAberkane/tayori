import { afterEach, describe, expect, it } from "vitest";
import { disableContextMenu, installNavigationGuard } from "./navigationGuard";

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

describe("disableContextMenu", () => {
  it("coupe le menu partout sauf dans les champs de saisie", () => {
    const remove = disableContextMenu();
    document.body.innerHTML = '<p><a>lien</a></p><input /><textarea></textarea>';
    const blocked = (selector: string) => {
      const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
      document.querySelector(selector)!.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(blocked("a")).toBe(true);
    expect(blocked("p")).toBe(true);
    expect(blocked("input")).toBe(false);
    expect(blocked("textarea")).toBe(false);
    remove();
    expect(blocked("p")).toBe(false);
    document.body.innerHTML = "";
  });
});
