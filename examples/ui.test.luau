-- Capture with --empty --capture image --capture-player 1
headless.runClients([[
local player = game.Players.LocalPlayer
local root = player.PlayerGui
local screen = Instance.new("ScreenGui", root)
screen.ZIndexBehavior = Enum.ZIndexBehavior.Sibling
local rgb = Color3.fromRGB
local function panel(parent, class, x, y, w, h, color, radius)
 local f = Instance.new(class, parent)
 f.Position = UDim2.fromOffset(x, y)
 f.Size = UDim2.fromOffset(w, h)
 f.BorderSizePixel = 0
 if color then f.BackgroundColor3 = color else f.BackgroundTransparency = 1 end
 if radius then Instance.new("UICorner", f).CornerRadius = UDim.new(0, radius) end
 return f
end
local white, mint = rgb(247,250,255), rgb(104,239,201)
local function label(parent, value, x, y, w, size, color)
 local t = panel(parent,"TextLabel",x,y,w,size+14)
 t.Text, t.TextSize, t.TextColor3 = value, size, color
 t.TextXAlignment, t.Font = Enum.TextXAlignment.Left, Enum.Font.GothamBold
 return t
end
local bg = panel(screen,"Frame",0,0,1280,720,white)
bg.Size = UDim2.fromScale(1,1)
local gradient = Instance.new("UIGradient",bg)
gradient.Color = ColorSequence.new(rgb(14,25,49),rgb(42,61,103))
gradient.Rotation = 35
local card = panel(bg,"Frame",0,0,540,458,rgb(17,27,48),24)
card.AnchorPoint,card.Position = Vector2.new(.5,.5), UDim2.fromScale(.5,.5)
local stroke = Instance.new("UIStroke",card)
stroke.Color,stroke.Transparency = white,.8
label(card,"EXPEDITION   /   07",36,26,400,15,mint)
label(card,"Daily missions",34,59,470,38,white)
local rows = panel(card,"Frame",36,136,468,190)
local list = Instance.new("UIListLayout",rows)
list.Padding = UDim.new(0,12)
list.SortOrder = Enum.SortOrder.LayoutOrder
for i,mission in {"Collect 10 crystals","Visit the observatory","Finish a night run"} do
 local row = panel(rows,"Frame",0,0,468,54,rgb(34,48,75),12)
 row.LayoutOrder = i
 local dot = panel(row,"Frame",18,20,14,14,if i==3 then rgb(104,122,150) else mint,7)
 label(row,mission,48,10,330,18,white)
 label(row,({"10 / 10","1 / 1","0 / 1"})[i],390,12,75,15,if i==3 then white else mint)
end
local button = panel(card,"TextButton",36,360,468,62,mint,14)
button.Text,button.TextColor3,button.TextSize,button.Font = "Claim rewards",rgb(12,48,54),21,Enum.Font.GothamBold
]])
