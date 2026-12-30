// V1 opens an existing index automatically but has no create-index button.
// Bootstrap only that empty index on the newly created local fixture. All
// document writes, queries and deletion go through the original UI.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';

export async function prepareSearch({ engine, host, port, username, password }) {
  assert.equal(host, '127.0.0.1');
  assert(Number.isInteger(port) && port >= 1024 && port <= 65535);
  const index = 'gpui_sample';
  async function request(method, path, body) {
    const headers = {};
    if (engine === 'couchdb') {
      assert.equal(username, 'probe');
      assert.equal(password.length, 32);
      headers.Authorization = 'Basic ' + Buffer.from(username + ':' + password).toString('base64');
    }
    if (body) headers['Content-Type'] = 'application/json';
    const response = await fetch('http://' + host + ':' + port + path, {
      method, headers, body: JSON.stringify(body), redirect: 'error', signal: AbortSignal.timeout(8000),
    });
    assert(response.ok, engine + ' fixture setup returned ' + response.status);
    if (engine === 'hbase') return response.text();
    return response.json();
  }
  switch (engine) {
    case 'hbase':
      return request('PUT', '/' + index + '/schema', {
        name: index, ColumnSchema: [{ name: 'cf' }],
      });
    case 'dynamodb': {
      // Use only the throwaway local image, without reading AWS credentials or proxy settings.
      const body = {
        TableName: index,
        KeySchema: [{ AttributeName: 'id', KeyType: 'HASH' }],
        AttributeDefinitions: [{ AttributeName: 'id', AttributeType: 'S' }],
        BillingMode: 'PAY_PER_REQUEST',
      };
      const output = execFileSync('curl', [
        '-q', '-fsS', '--noproxy', '*', '--max-time', '8',
        '--aws-sigv4', 'aws:amz:us-east-1:dynamodb', '-u', 'local:local',
        '-H', 'Content-Type: application/x-amz-json-1.0',
        '-H', 'X-Amz-Target: DynamoDB_20120810.CreateTable',
        '-d', JSON.stringify(body), 'http://' + host + ':' + port + '/',
      ]);
      assert.equal(JSON.parse(output).TableDescription.TableName, index);
      return;
    }
    case 'milvus': {
      const res = await request('POST', '/v2/vectordb/collections/create', {
        collectionName: index, dimension: 4, autoID: false,
      });
      assert.equal(res.code, 0);
      return;
    }
    case 'solr':
      return request('GET', '/solr/admin/cores?action=CREATE&name=' + index + '&wt=json');
    case 'chromadb':
      return request('POST', '/api/v2/tenants/default_tenant/databases/default_database/collections', {
        name: index,
      });
    case 'elasticsearch':
    case 'easysearch':
      return request('PUT', '/' + index, {
        settings: { number_of_shards: 1, number_of_replicas: 0, refresh_interval: '100ms' },
      });
    case 'couchdb':
      return request('PUT', '/' + index);
    case 'weaviate':
      return request('POST', '/v1/schema', {
        class: 'GpuiSample', vectorizer: 'none', properties: [{ name: 'title', dataType: ['text'] }],
      });
    case 'qdrant':
      return request('PUT', '/collections/' + index, { vectors: { size: 4, distance: 'Cosine' } });
    case 'meilisearch': {
      const { taskUid } = await request('POST', '/indexes', { uid: index, primaryKey: 'id' });
      assert(Number.isInteger(taskUid));
      for (let i = 0; i < 100; i++) {
        const { status } = await request('GET', '/tasks/' + taskUid);
        if (status === 'succeeded') return;
        assert(['enqueued', 'processing'].includes(status), 'Meilisearch fixture setup ' + status);
        await sleep(100);
      }
      throw new Error('Meilisearch index creation did not finish');
    }
    default:
      throw new Error('Unexpected search fixture');
  }
}
