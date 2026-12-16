/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        // Windows 11 dark surfaces
        surface: {
          base: "#181818",
          raised: "#1e1e1e",
          card: "#252525",
          hover: "#2d2d2d",
        },
        accent: {
          DEFAULT: "#0078D4",
          hover: "#1a86d9",
          soft: "#2563EB",
        },
        stroke: {
          subtle: "rgba(255, 255, 255, 0.08)",
          strong: "rgba(255, 255, 255, 0.14)",
        },
      },
      fontFamily: {
        sans: [
          "Segoe UI Variable Text",
          "Segoe UI Variable",
          "Segoe UI",
          "system-ui",
          "-apple-system",
          "sans-serif",
        ],
        display: [
          "Segoe UI Variable Display",
          "Segoe UI Variable",
          "Segoe UI",
          "system-ui",
          "sans-serif",
        ],
      },
      borderRadius: {
        win: "8px",
        card: "12px",
      },
      boxShadow: {
        card: "0 1px 2px rgba(0, 0, 0, 0.35)",
        hero: "0 18px 40px -24px rgba(0, 120, 212, 0.55)",
        flyout: "0 16px 40px rgba(0, 0, 0, 0.55)",
      },
      keyframes: {
        "fade-in": {
          from: { opacity: "0", transform: "translateY(4px)" },
          to: { opacity: "1", transform: "translateY(0)" },
        },
        "pulse-soft": {
          "0%, 100%": { opacity: "1" },
          "50%": { opacity: "0.55" },
        },
      },
      animation: {
        "fade-in": "fade-in 180ms ease-out both",
        "pulse-soft": "pulse-soft 2.4s ease-in-out infinite",
      },
    },
  },
  plugins: [],
};
