return function(host, root, images, imageOf, rgb)
	local items, cache, screens = {}, {}, {}
	local function sort(entries)
		table.sort(entries, function(a, b)
			if a.z == b.z then
				return a.index < b.index
			end
			return a.z < b.z
		end)
	end
	if root:IsA("SurfaceGui") then
		table.insert(screens, { obj = root })
	else
		for i, g in root:GetDescendants() do
			if g:IsA("ScreenGui") and g.Enabled and g:FindFirstAncestorOfClass("PlayerGui") then
				table.insert(screens, { obj = g, z = g.DisplayOrder, index = i })
			end
		end
	end
	sort(screens)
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
		if g:IsA("TextLabel") or g:IsA("TextButton") or g:IsA("TextBox") then
			local label, placeholder = host.label(g, s)
			if stroke and stroke.ApplyStrokeMode.Name == "Contextual" then
				label.outline = stroke.Thickness * s
				label.ink = rgb(stroke.Color)
				label.alpha = 1 - stroke.Transparency
				stroke = nil
			elseif g.TextStrokeTransparency < 1 then
				label.outline = s
				label.ink = rgb(g.TextStrokeColor3)
				label.alpha = 1 - g.TextStrokeTransparency
			end
			if label.value ~= "" then
				add(if placeholder then g.PlaceholderColor3 else g.TextColor3, g.TextTransparency).text = label
			end
		end
		if stroke then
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
			local b = host.guiLayout(g, cache)
			local mid = b.pos + b.size * 0.5
			local d = mid - pivot
			local c, s = math.cos(math.rad(angle)), math.sin(math.rad(angle))
			entry.center = center + Vector2.new(c * d.X - s * d.Y, s * d.X + c * d.Y)
			entry.angle = angle + g.Rotation
			entry.box, entry.clip, entry.index = b, clip, #entries + 1
			table.insert(entries, entry)
			local bounds = clip
			if g.ClipsDescendants and entry.angle == 0 then
				local p, e = b.pos, b.pos + b.size
				bounds =
					{ math.max(clip[1], p.X), math.max(clip[2], p.Y), math.min(clip[3], e.X), math.min(clip[4], e.Y) }
			end
			visit(g, bounds, entry.angle, entry.center, mid, entries, global)
		end
	end
	local viewport
	for _, screen in screens do
		local g = screen.obj
		viewport = host.guiLayout(g, cache).viewport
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
