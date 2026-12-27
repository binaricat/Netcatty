#!/usr/bin/env python3
import sys

if sys.platform != 'darwin':
    sys.exit('Use the macOS launcher on a Mac')

from unix_cargo import main

sys.exit(main())
