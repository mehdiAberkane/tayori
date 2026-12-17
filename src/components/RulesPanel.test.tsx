import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { RulesPanel } from "./RulesPanel";
import { describeRule, type Rule, type RuleDraft } from "../services/rules";
import type { Category } from "../services/categories";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const sources = [{ id: 3, title: "Blog" } as Source];
const categories: Category[] = [{ id: 8, name: "Sécurité", color: null }];
const rule = (over: Partial<Rule> = {}): Rule => ({
  id: 1,
  sourceId: null,
  categoryId: null,
  word: null,
  wholeWord: false,
  minSeverity: null,
  markRead: false,
  keep: false,
  notify: false,
  ...over,
});

let saved: Rule[];
const button = () => screen.getByRole<HTMLButtonElement>("button", { name: "Ajouter la règle" });
const box = (name: string | RegExp) => screen.getByRole<HTMLInputElement>("checkbox", { name });
const choose = (label: string, value: string) =>
  fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe("RulesPanel", () => {
  beforeEach(() => {
    saved = [];
    invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "list_categories") return categories;
      if (cmd === "add_rule") {
        saved = [...saved, { ...(args as { rule: RuleDraft }).rule, id: saved.length + 1 }];
      }
      if (cmd === "delete_rule") {
        saved = saved.filter((r) => r.id !== (args as { id: number }).id);
      }
      return saved;
    });
  });
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("crée « source X et mot Y → garder et notifier », puis la supprime", async () => {
    render(<RulesPanel sources={sources} />);
    expect(await screen.findByText("Aucune règle.")).toBeTruthy();
    expect(button().disabled).toBe(true);
    choose("Source ou catégorie", "source:3");
    choose("Mot à chercher", "tauri");
    expect(button().disabled).toBe(true);
    fireEvent.click(box(/Garder/));
    fireEvent.click(box("Notifier"));
    fireEvent.click(button());

    const text = "Si source « Blog » et mot « tauri » → garder et notifier";
    expect(await screen.findByText(text)).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("add_rule", {
      rule: {
        sourceId: 3,
        categoryId: null,
        word: "tauri",
        wholeWord: false,
        minSeverity: null,
        markRead: false,
        keep: true,
        notify: true,
      },
    });
    expect(box("Notifier").checked).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: `Supprimer la règle : ${text}` }));
    expect(await screen.findByText("Aucune règle.")).toBeTruthy();
  });

  it("« marquer lu » et « notifier » s'excluent", () => {
    render(<RulesPanel sources={sources} />);
    fireEvent.click(box("Notifier"));
    fireEvent.click(box("Marquer lu"));
    expect([box("Notifier").checked, box("Marquer lu").checked]).toEqual([false, true]);
    fireEvent.click(box("Notifier"));
    expect([box("Notifier").checked, box("Marquer lu").checked]).toEqual([true, false]);
    // Une action sans condition ne suffit pas, un mot vide non plus.
    choose("Mot à chercher", "  ");
    expect(button().disabled).toBe(true);
  });

  it("une catégorie remplace la source choisie, et un refus s'affiche", async () => {
    render(<RulesPanel sources={sources} />);
    await waitFor(() =>
      expect(within(screen.getByLabelText("Source ou catégorie")).getByText("Sécurité")).toBeTruthy(),
    );
    choose("Source ou catégorie", "source:3");
    choose("Source ou catégorie", "category:8");
    choose("Sévérité", "high");
    fireEvent.click(box("Mot entier"));
    fireEvent.click(box("Marquer lu"));
    invokeMock.mockRejectedValueOnce("cette règle existe déjà");
    fireEvent.click(button());
    expect((await screen.findByRole("alert")).textContent).toBe("cette règle existe déjà");
    expect(invokeMock).toHaveBeenCalledWith("add_rule", {
      rule: expect.objectContaining({ sourceId: null, categoryId: 8, word: null, minSeverity: "high" }),
    });
  });

  it("décrit chaque condition et chaque action", () => {
    const text = (over: Partial<Rule>) => describeRule(rule(over), sources, categories);
    expect(text({ categoryId: 8, minSeverity: "high", markRead: true })).toBe(
      "Si catégorie « Sécurité » et sévérité élevée ou plus → marquer lu",
    );
    expect(text({ word: "CVE", wholeWord: true, minSeverity: "critical", keep: true })).toBe(
      "Si mot entier « CVE » et sévérité critique → garder",
    );
    expect(text({ sourceId: 99, keep: true })).toBe("Si source « ? » → garder");
  });
});
