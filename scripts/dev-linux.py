#!/usr/bin/env python3
import sys

if sys.platform != 'linux':
    sys.exit('Use the Linux launcher on Linux')

from unix_cargo import main

sys.exit(main())
