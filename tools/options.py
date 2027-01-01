"""The options of the tools that take them as `--name=value`."""
import os
import sys


def options(known):
    """The `--name=value` options given, each one of `known`, which has spaces between. Anything else
    ends the run: `--dz=` was passed to two tools that read `DZ`, and what they tested was another `dz`."""
    opt = {}
    for given in sys.argv[1:]:
        name, is_set, value = given[2:].partition("=")
        if not given.startswith("--") or not is_set or name not in known.split():
            sys.exit("%s: no option `%s`; there are --%s=, and `DZ` names the compiler"
                     % (os.path.basename(sys.argv[0]), given, "=, --".join(known.split())))
        opt[name] = value
    return opt
