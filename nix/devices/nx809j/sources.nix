# Pinned public sources for the Nubia RedMagic 11 Pro (NX809J) boot chain.
# The pins come from the tsurugi bring-up brief (2026-11-30); each hash is the
# one Nix computed for that commit. Phone-specific inputs (uefi_a, abl) are
# not here: they enter through requireFile (./inputs.nix).
{ fetchFromGitHub }:
{
  # Device files, kernel config fragment, uefi/ and uefi/canoe/ scripts and
  # patches. Reixo0/nx809j-mainline at 2026-11-30.
  port = fetchFromGitHub {
    owner = "Reixo0";
    repo = "nx809j-mainline";
    rev = "6a674f02bc544e5d988c70c6d348151899d85f1b";
    hash = "sha256-4HYZXKhcHn4K6lrb9HqVMqdGicwS3vinngcHsWHRFPY=";
  };

  # The kernel: branch nx809j (linux-next 20261022 + the port's patches/).
  linux = fetchFromGitHub {
    owner = "Reixo0";
    repo = "linux";
    rev = "8ad4fba4d52e822e997eee1aad66dc51bd5ac7fe";
    hash = "sha256-I8uHcvfmaXUPHMMXg4bCc3UNkS23DZSS9xQ4ilmMuBQ=";
  };

  # Canoe boot manager (CANOE-BDS 7.0.11), its ABL patcher and canoe-image.
  canoe = fetchFromGitHub {
    owner = "1vivy";
    repo = "gbl_root_canoe";
    rev = "ae950bb4fb296e60f12db75d872cd20c796d7f99";
    hash = "sha256-zH+y3idH6K6F4W+wJGVdYqZ11o+vvmBqt9Xj0sT3AJ0=";
  };

  # The Mu-Silicium device port: nx809jPkg, driver extraction and patches,
  # esp-dispatch.
  muNx809j = fetchFromGitHub {
    owner = "Reixo0";
    repo = "mu-silicium-nx809j";
    rev = "1379a965ebc223f6dfd953465a3fb81b6fd917f6";
    hash = "sha256-VF3znuwvLxW3Z91TdUqR1YcMcuFw1IBIU/fJNafVcBU=";
  };
}
