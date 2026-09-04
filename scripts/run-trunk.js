/** Runs Trunk with a value it accepts for NO_COLOR. */
const { spawnSync } = require("child_process");

const result = spawnSync("trunk", process.argv.slice(2), {
    cwd: "frontend",
    env: { ...process.env, NO_COLOR: "true" },
    shell: process.platform === "win32",
    stdio: "inherit",
});

if (result.error) {
    console.error(`Could not start Trunk: ${result.error.message}`);
    process.exit(1);
}
process.exit(result.status ?? 1);
