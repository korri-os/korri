# The product module checks, one per topic (issue #667). Each evaluates only
# the systems its assertions need and reports every failing assertion.
args:
let
  common = import ./common.nix args;
  checkFor = topic: import ./${topic}.nix common;
in
{
  korri-product-module-settings = checkFor "settings";
  korri-product-module-units = checkFor "units";
  korri-product-module-native = checkFor "native";
  korri-product-module-publishers = checkFor "publishers";
  korri-product-module-compositor = checkFor "compositor";
  korri-product-module-devices = checkFor "devices";
}
