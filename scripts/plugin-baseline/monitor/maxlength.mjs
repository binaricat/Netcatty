// node scripts/plugin-baseline/monitor/maxlength.mjs target/plugin-reference.EN [target/plugin-reference.ZH]
import { runFieldProbe } from './field-reference.mjs';

await runFieldProbe('maxlength');
