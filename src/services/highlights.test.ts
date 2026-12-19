import { describe, expect, it } from "vitest";
import { splitMarks } from "./highlights";

describe("splitMarks", () => {
  it("découpe le texte autour des passages surlignés", () => {
    expect(
      splitMarks("Un texte avec un passage, puis un autre passage.", [
        "passage",
      ]),
    ).toEqual([
      ["Un texte avec un ", false],
      ["passage", true],
      [", puis un autre ", false],
      ["passage", true],
      [".", false],
    ]);
  });

  it("préfère le passage le plus long au même endroit et ignore les vides", () => {
    expect(splitMarks("abc def", ["", "abc", "abc def"])).toEqual([
      ["abc def", true],
    ]);
    expect(splitMarks("rien ici", ["absent"])).toEqual([["rien ici", false]]);
    expect(splitMarks("", ["x"])).toEqual([]);
  });
});
