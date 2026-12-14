# The Core contracts a plugin folder type-checks against (ADR 0107). A plugin
# repository reads them from its korri input; no host binary enters here.
{
  pluginContract = builtins.path {
    path = ../../../contracts/generated/korrid.ts;
    name = "korrid.ts";
  };
  # korrid.ts imports the surface treaty's types from ./surface: place this
  # file beside it as surface.ts.
  pluginSurfaceContract = builtins.path {
    path = ../../../contracts/generated/surface.ts;
    name = "surface.ts";
  };
  # The shared setting identifiers are a separate generated treaty too.
  pluginSettingsContract = builtins.path {
    path = ../../../contracts/generated/settings.ts;
    name = "settings.ts";
  };
}
