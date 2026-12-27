// Execute the driver's actual catalog SQL over a local INFORMATION_SCHEMA
// fixture. Server and GPUI checks run separately against the pinned image.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const root = resolve(process.argv[2]);
const loader = createRequire(resolve(root, 'package.json'))('tsx/cjs/api');
const { MysqlDriver } = loader.require(resolve(root, 'src/drivers/mysqlDriver.ts'), import.meta.url);
const db = new DatabaseSync(':memory:');
try {
  db.exec(`
    ATTACH DATABASE ':memory:' AS INFORMATION_SCHEMA;
    CREATE TABLE INFORMATION_SCHEMA.TABLES (
      TABLE_SCHEMA TEXT, TABLE_NAME TEXT, TABLE_TYPE TEXT,
      ENGINE TEXT, TABLE_ROWS INTEGER, DATA_LENGTH INTEGER, INDEX_LENGTH INTEGER, TABLE_COMMENT TEXT
    );
    INSERT INTO INFORMATION_SCHEMA.TABLES VALUES
      ('probe','normal','BASE TABLE','InnoDB',12,42,8,'example'),
      ('probe','analytic','TABLE','OLAP',4,9,NULL,'target'),
      ('probe','summary','VIEW',NULL,NULL,NULL,NULL,NULL),
      ('probe','rollup','MATERIALIZED VIEW',NULL,NULL,NULL,NULL,NULL),
      ('other','analytic','TABLE','OLAP',7,11,4,'wrong schema');
  `);
  for (const name of ['starrocks', 'mysql', 'mariadb', 'doris', 'custom_mysql']) {
    const driver = new MysqlDriver(name);
    driver.query = async (sql, { params }) => {
      assert.deepEqual(params, ['probe']);
      const statement = db.prepare(sql);
      statement.setReturnArrays(true);
      return { results: [{ rows: statement.all(...params) }] };
    };
    const tables = await driver.listTables('probe');
    const names = name === 'starrocks' ? ['analytic', 'normal'] : ['normal'];
    assert.deepEqual(tables.map(t => t.name), names, name);
    assert.equal(tables.at(-1).sizeBytes, 50);
    if (name === 'starrocks') {
      assert.equal(tables[0].comment, 'target');
      assert.equal(tables[0].sizeBytes, 9);
    }
  }
  console.log('StarRocks table types, schema and MySQL-family filters verified');
} finally {
  db.close();
}
