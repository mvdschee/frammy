-- The whole instance settings document becomes one JSON blob: the provider
-- configuration folds in from the normalized tables, and the pre-selected
-- per-provider defaults move from the map into the provider entries.
INSERT OR REPLACE INTO instance_kv (key, value)
SELECT 'settings',
	json_set(
		json(COALESCE((SELECT value FROM instance_kv WHERE key = 'settings'), '{}')),
		'$.providers',
		json(COALESCE((
			SELECT json_group_array(json_object(
				'provider', p.provider,
				'enabled', json(CASE WHEN p.enabled != 0 THEN 'true' ELSE 'false' END),
				'zero_retention', json(CASE WHEN p.zero_retention != 0 THEN 'true' ELSE 'false' END),
				'compaction_model', json(CASE WHEN p.compaction_model IS NULL THEN 'null' ELSE json_quote(p.compaction_model) END),
				'models', json(COALESCE((
					SELECT json_group_array(am.model)
					FROM instance_allowed_models am
					WHERE am.provider = p.provider
				), '[]'))
			))
			FROM provider_config p
		), '[]'))
	);

DROP TABLE provider_config;
DROP TABLE instance_allowed_models;

UPDATE instance_kv
SET value = json_remove(
	json_set(
		value,
		'$.providers',
		json((
			SELECT json_group_array(
				json_set(
					je.value,
					'$.default_model',
					json_extract(instance_kv.value, '$.model_defaults.' || json_extract(je.value, '$.provider'))
				)
			)
			FROM json_each(instance_kv.value, '$.providers') je
		))
	),
	'$.model_defaults'
)
WHERE key = 'settings'
	AND json_type(value, '$.model_defaults') = 'object'
	AND json_type(value, '$.providers') = 'array';
