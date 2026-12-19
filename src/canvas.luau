return function(host, imageOf, rgb)
	local ui = host.ui
	local function sort(entries)
		table.sort(entries, function(a, b)
			if a.z == b.z then
				return a.index < b.index
			end
			return a.z < b.z
		end)
	end
	local function gradient(g)
		local grad = g:FindFirstChildOfClass("UIGradient")
		if not grad or not grad.Enabled then
			return nil
		end
		local colors, alpha = {}, {}
		for _, k in grad.Color.Keypoints do
			table.insert(colors, { k.Time, k.Value.R, k.Value.G, k.Value.B })
		end
		for _, k in grad.Transparency.Keypoints do
			table.insert(alpha, { k.Time, 1 - k.Value })
		end
		return { colors = colors, alpha = alpha, rotation = grad.Rotation, offset = { grad.Offset.X, grad.Offset.Y } }
	end
	return function(root, images)
		local items, cache, canvases = {}, {}, {}
		if root:IsA("SurfaceGui") then
			table.insert(canvases, { obj = root })
		else
			for i, g in root:GetDescendants() do
				if g:IsA("ScreenGui") and g.Enabled and g:FindFirstAncestorOfClass("PlayerGui") then
					table.insert(canvases, { obj = g, z = g.DisplayOrder, index = i })
				end
			end
		end
		sort(canvases)
		local function paint(entry)
			local g, b = entry.obj, entry.box
			local p, n, s = entry.center, b.size, b.scale
			if n.X <= 0 or n.Y <= 0 then
				return
			end
			local radius = 0
			local corner = g:FindFirstChildOfClass("UICorner")
			if corner then
				local u = corner.CornerRadius
				radius = u.Scale * math.min(n.X, n.Y) + u.Offset * s
			end
			local grad = gradient(g)
			local function add(color, transparency)
				local item = {
					rect = { p.X, p.Y, n.X, n.Y },
					clip = entry.clip,
					rotation = entry.angle,
					radius = radius,
					color = rgb(color),
					opacity = 1 - transparency,
					gradient = grad,
				}
				table.insert(items, item)
				return item
			end
			if g.BackgroundTransparency < 1 then
				if g.BorderSizePixel > 0 and not corner then
					local border = add(g.BorderColor3, g.BackgroundTransparency)
					border.stroke = g.BorderSizePixel * s
					border.gradient = nil
				end
				add(g.BackgroundColor3, g.BackgroundTransparency)
			end
			if (g:IsA("ImageLabel") or g:IsA("ImageButton")) and g.ImageTransparency < 1 then
				local id = imageOf(g.ImageContent, images)
				if id then
					local item = add(g.ImageColor3, g.ImageTransparency)
					local o, z = g.ImageRectOffset, g.ImageRectSize
					item.image = id
					item.source = { o.X, o.Y, z.X, z.Y }
					item.mode = g.ScaleType.Name
				end
			end
			local stroke = g:FindFirstChildOfClass("UIStroke")
			if stroke and not stroke.Enabled then
				stroke = nil
			end
			if ui.isText(g) then
				local label, placeholder = ui.label(g, s)
				if stroke and stroke.ApplyStrokeMode.Name == "Contextual" then
					label.outline = {
						width = stroke.Thickness * s,
						color = rgb(stroke.Color),
						opacity = 1 - stroke.Transparency,
					}
					stroke = nil
				elseif g.TextStrokeTransparency < 1 then
					label.outline = {
						width = s,
						color = rgb(g.TextStrokeColor3),
						opacity = 1 - g.TextStrokeTransparency,
					}
				end
				if label.value ~= "" and (g.TextTransparency < 1 or (label.outline and label.outline.opacity > 0)) then
					add(if placeholder then g.PlaceholderColor3 else g.TextColor3, g.TextTransparency).text = label
				end
			end
			if stroke and stroke.Transparency < 1 then
				local item = add(stroke.Color, stroke.Transparency)
				item.stroke = stroke.Thickness * s
				item.gradient = gradient(stroke)
			end
		end
		local function visit(parent, clip, angle, center, pivot, entries, global)
			local children = {}
			for i, g in parent:GetChildren() do
				if g:IsA("GuiObject") and g.Visible then
					table.insert(children, { obj = g, z = g.ZIndex, index = i })
				end
			end
			if not global then
				sort(children)
			end
			for _, entry in children do
				local g = entry.obj
				local b = ui.box(g, cache)
				local mid = b.pos + b.size * 0.5
				local d = mid - pivot
				local c, s = math.cos(math.rad(angle)), math.sin(math.rad(angle))
				entry.center = center + Vector2.new(c * d.X - s * d.Y, s * d.X + c * d.Y)
				entry.angle = angle + g.Rotation
				entry.box, entry.clip, entry.index = b, clip, #entries + 1
				table.insert(entries, entry)
				local bounds = clip
				local turn = entry.angle % 360
				if g.ClipsDescendants and (turn < 1e-4 or turn > 360 - 1e-4) then
					local half = b.size * 0.5
					local p, e = entry.center - half, entry.center + half
					bounds = {
						math.max(clip[1], p.X),
						math.max(clip[2], p.Y),
						math.min(clip[3], e.X),
						math.min(clip[4], e.Y),
					}
				end
				visit(g, bounds, entry.angle, entry.center, mid, entries, global)
			end
		end
		local viewport
		for _, canvas in canvases do
			local g = canvas.obj
			viewport = ui.box(g, cache).viewport
			local entries = {}
			local global = g.ZIndexBehavior.Name == "Global"
			visit(g, { 0, 0, viewport.X, viewport.Y }, 0, Vector2.zero, Vector2.zero, entries, global)
			if global then
				sort(entries)
			end
			for _, entry in entries do
				paint(entry)
			end
		end
		if #items > 0 then
			return { viewport = { viewport.X, viewport.Y }, items = items }
		end
	end
end
