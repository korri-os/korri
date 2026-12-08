import type {
  PluginLaunchInput,
  PluginLaunchOutput,
} from "../../../contracts/generated/korrid"

// dev-loop-bench's plugin fixture (nix/dev-loop/layers.sh, layer "plugin").
// The bench edits `title` and times korri-plugin-dev until korrid has
// rescanned the edited source. The program is GNU hello from the nixpkgs
// that flake.lock pins, so resolving it downloads and never compiles.
export const name = "dev-loop"
export const title = "Dev loop fixture"
export const description = "dev-loop-bench's plugin fixture; launches nothing useful."

export const systems = {
  "dev-loop": { title: "Dev loop", content: { extensions: ["devloop"] } },
}

// DEV-ONLY (Korri dev_plugins) placeholder shape: programs.<name>.nix = { flake, run? }.
export const programs = {
  hello: { nix: { flake: "github:NixOS/nixpkgs/4975466d324710c576dc11ad614684e6bd8cad8e#hello", run: "bin/hello" } },
}

export const runners = {
  hello: {
    program: "hello",
    systems: ["dev-loop"],
  },
}

function prepareLaunch(input: PluginLaunchInput): PluginLaunchOutput {
  return {
    command: input.program,
    args: [],
    directories: [],
    env: {},
    envUnset: [],
  }
}

export const handlers = {
  "launch.prepare": prepareLaunch,
}
