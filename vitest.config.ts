import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    // `npm run test:coverage` (lancé par la CI) échoue quand la couverture
    // passe sous ces seuils. Ils sont fixés juste sous le niveau atteint :
    // les monter quand des tests s'ajoutent, ne jamais les baisser.
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      // main.tsx ne fait que monter App, dans l'application réelle.
      exclude: ["src/**/*.test.{ts,tsx}", "src/main.tsx", "src/vite-env.d.ts"],
      reporter: ["text", "html"],
      // Atteint le 09/12/2026 (TAY-15) : 88.78 / 80 / 86.28 / 91.28 %.
      thresholds: { statements: 88.7, branches: 79.9, functions: 86.2, lines: 91.2 },
    },
  },
});
