'use strict';
/**
 * Fake omp print mode for the squad leader and judge turns: the test passes it as the omp command
 * (file = a Node executable, args = [this file]); see _cli.cjs for the config keys.
 */
require('./_cli.cjs').play('omp-leader');
