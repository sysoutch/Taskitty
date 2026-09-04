/** Tailwind build for the Taskitty UI (run by the Trunk pre-build hook).
 *  Theme colors are shadcn/ui HSL variables defined in style/tailwind.css. */
const os = require("os");
const path = require("path");

// leptos-shadcn components embed their Tailwind utility classes inside their own
// crate sources (e.g. BUTTON_CLASS), which live in the cargo registry rather than
// this workspace — they must be scanned or the components render unstyled.
const registrySrc = path.join(os.homedir(), ".cargo", "registry", "src").replace(/\\/g, "/");

module.exports = {
    content: [
        "./index.html",
        "./src/**/*.rs",
        `${registrySrc}/*/leptos-shadcn-*/**/*.rs`,
    ],
    theme: {
        extend: {
            colors: {
                border: "hsl(var(--border))",
                input: "hsl(var(--input))",
                ring: "hsl(var(--ring))",
                background: "hsl(var(--background))",
                foreground: "hsl(var(--foreground))",
                primary: { DEFAULT: "hsl(var(--primary))", foreground: "hsl(var(--primary-foreground))" },
                secondary: { DEFAULT: "hsl(var(--secondary))", foreground: "hsl(var(--secondary-foreground))" },
                destructive: { DEFAULT: "hsl(var(--destructive))", foreground: "hsl(var(--destructive-foreground))" },
                muted: { DEFAULT: "hsl(var(--muted))", foreground: "hsl(var(--muted-foreground))" },
                accent: { DEFAULT: "hsl(var(--accent))", foreground: "hsl(var(--accent-foreground))" },
                popover: { DEFAULT: "hsl(var(--popover))", foreground: "hsl(var(--popover-foreground))" },
                card: { DEFAULT: "hsl(var(--card))", foreground: "hsl(var(--card-foreground))" },
            },
        },
    },
    plugins: [],
};
